//! Native CLI handlers owned by `rust-28f` (see `steps/mod.rs`): the job
//! search measure of US-116 (`src/careerbrew/jobs/search.py`).
//!
//! `jobs search-start` and `jobs hours` write the settings and the hours
//! log; `jobs metric` and `jobs week --json` read every search number;
//! `jobs plan --json` writes the dated week plan.
//!
//! Without `--json`, `jobs week` and `jobs plan` end with a run page
//! (`super::run_page`).
//!
//! Refused (exit 64, Python runs them):
//! - without `--json`: a team settings layer, or a zone the page clock could
//!   read differently.
//! - a folder with any `tutor/` file or a teach log: card reviews, drill and
//!   exercise attempts and lessons add hours and practice numbers through the
//!   tutor modules, which stay Python. With neither, every clock is empty and
//!   both practice numbers are 0.
//! - plans with owner drill or funnel settings, and the funnel comparison metric;
//! - every error path (a bad date or number, a cap under the plan's week),
//!   a corporate machine, and any value Python would read or print in a way
//!   this module does not copy byte for byte (a non-ISO date Python still
//!   parses, a non-ASCII company, a float outside the plain `repr` range).
//! - `jobs hours` for a day before a set start (a note says no total counts
//!   it, issue 767).
//! - a folder with a saved job-switch plan (`out/reports/job-switch-*.json`):
//!   its weeks set the hours and weeks target (issue 534), and reading that
//!   plan stays Python (`center.switch`). Without one the target is 3x the
//!   baseline and `target_source` is "factor".
//!
//! - a folder with a career-ops tracker (`career-ops/data/applications.md`
//!   or `career-ops/applications.md`): its rows join the funnel (issue 715),
//!   and reading them stays Python (`career_ops.applications`).
//!
//! Every refusal comes before any write.
use super::rust18::{ok, py_now, py_now_utc, read_map_yaml, zone_name};
use super::{run_page, Ctx};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_career::when;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28f.rs`.
pub const COMMANDS: &[&str] = &[
    "jobs.search-start",
    "jobs.hours",
    "jobs.metric",
    "jobs.week",
    "jobs.plan",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28f",
    commands: COMMANDS,
    run,
};

const BASELINE_HOURS: f64 = 234.0;
const BASELINE_WEEKS: f64 = 39.0;
const TARGET_FACTOR: f64 = 3.0;
const PIVOT_FACTOR: f64 = 2.0;
const HOURS_PER_WEEK: f64 = 6.0;
const CAP_HOURS_WEEK: f64 = 8.0;
const MAX_HOURS_PER_WEEK: f64 = 7.0 * 24.0;
const KINDS: &[&str] = &[
    "apply",
    "referral",
    "research",
    "prep",
    "interview",
    "negotiate",
    "other",
];
const FUNNEL: [&str; 4] = ["applied", "screen", "onsite", "offer"];
const STAGES: &[&str] = &[
    "applied",
    "screen",
    "onsite",
    "offer",
    "rejected",
    "withdrawn",
];
const PIVOT_LINES: &[&str] = &["past-pivot", "past-pivot-hours"];
const METRICS: &[(&str, &str, &str)] = &[
    ("hours-per-offer", "hours", "hours of job-search work per offer; with no offer yet, hours so far (a lower bound)"),
    ("weeks-to-offer", "weeks", "calendar weeks from the search start to the first offer; with no offer yet, weeks so far (a lower bound)"),
    ("hours-total", "hours", "job-search hours since the start (owner log + careerbrew clocks)"),
    ("hours-week", "hours", "job-search hours in the last 7 days"),
    ("applied-to-screen", "ratio", "companies that reached a screen per company applied to"),
    ("screen-to-onsite", "ratio", "companies that reached an onsite per company screened"),
    ("onsite-to-offer", "ratio", "companies that made an offer per company onsite"),
    ("drill-score", "ratio", "mean rubric score of drill attempts in the last 14 days (0 to 1)"),
    ("card-retention", "ratio", "share of card reviews in the last 30 days recalled (0 to 1)"),
];

type Block = (f64, &'static str, &'static str);

const DAILY: &[Block] = &[
    (
        1.25,
        "cards: 15 min a day, 5 days (spaced retrieval, mixed topics)",
        "careerbrew cards review --count 20",
    ),
    (
        0.25,
        "weekly calibration: score yourself, then compare with the rubric and the funnel",
        "careerbrew jobs week",
    ),
];

/// `PHASES`: (first week, last week, phase, outcome, steps).
const PHASES: &[(i64, i64, &str, &str, &[Block])] = &[
    (
        1,
        1,
        "positioning",
        "profile and headline drafted; 6 STAR stories with numbers; search started",
        &[
            (
                1.5,
                "LinkedIn headline, about and top 3 roles for staff+ remote (draft only)",
                "careerbrew work linkedin",
            ),
            (
                1.5,
                "story bank: 6 stories (scope, ambiguity, influence, conflict, failure, mentoring)",
                "careerbrew prep story <title>",
            ),
            (
                1.0,
                "first staff system design drill with the worked example",
                "careerbrew drill speak sd-staff-feed-1-worked",
            ),
            (
                0.5,
                "set the interview goal and the daily minutes",
                "careerbrew goals set",
            ),
        ],
    ),
    (
        2,
        2,
        "target list",
        "30 remote staff+ companies tiered practice / target / dream; pay band checked",
        &[
            (
                1.5,
                "scan for openings and evaluate the best with career-ops",
                "careerbrew ops run scan",
            ),
            (
                1.5,
                "research the top 10 companies' loops",
                "careerbrew research page <url>",
            ),
            (
                1.0,
                "tier the list and read the season plan",
                "careerbrew jobs strategy",
            ),
            (
                0.5,
                "story bank: fill the numbers in each story",
                "careerbrew prep story <title>",
            ),
        ],
    ),
    (
        3,
        5,
        "applications and referrals",
        "5 to 8 applications a week (practice tier first); 2 referral asks drafted a week",
        &[
            (
                2.0,
                "apply: practice tier first, then target when the gates pass",
                "careerbrew jobs log <company> <tier> applied",
            ),
            (
                0.75,
                "draft 2 referral asks (you send them)",
                "careerbrew jobs strategy",
            ),
            (
                1.0,
                "2 drills: one coding, one staff system design (faded example)",
                "careerbrew drill session",
            ),
            (
                0.5,
                "log any hours careerbrew did not time",
                "careerbrew jobs hours <hours> --kind apply",
            ),
        ],
    ),
    (
        6,
        10,
        "interview loops",
        "every screen and onsite prepped; one timed mock a week; drill score rising",
        &[
            (
                1.0,
                "prep the next loop step for each live company",
                "careerbrew prep check <company>",
            ),
            (
                1.0,
                "one timed mock: 45 min, then the rubric",
                "careerbrew drill session",
            ),
            (
                1.5,
                "attend interviews and log the actual time",
                "careerbrew jobs hours <hours> --kind interview",
            ),
            (
                0.75,
                "keep 3 to 5 applications a week flowing (target, then dream)",
                "careerbrew jobs log <company> <tier> applied",
            ),
        ],
    ),
    (
        11,
        13,
        "negotiation",
        "offers compared on base, equity, level and remote terms; counter drafted",
        &[
            (
                1.5,
                "research the pay band for each live offer",
                "careerbrew prep check <company>",
            ),
            (
                1.5,
                "draft the counter and the questions (you send them)",
                "careerbrew interview <company>",
            ),
            (
                1.0,
                "keep one loop warm in case an offer falls through",
                "careerbrew drill session",
            ),
            (
                0.5,
                "log the outcome of each stage",
                "careerbrew jobs log <company> <tier> offer",
            ),
        ],
    ),
];

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !personal(ctx) || (name == "jobs.plan" && ctx.team_defaults_present()) {
        return None;
    }
    let terms = ctx.say_terms()?;
    let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let io = Io {
        ctx: &store_ctx,
        root: ctx.root.clone(),
    };
    match name {
        "jobs.search-start" => super::said(search_start(args, ctx, &io)?, &terms, super::Said::One),
        "jobs.hours" => super::said(hours(args, ctx, &io)?, &terms, super::Said::One),
        "jobs.metric" => metric(args, ctx, &io, &terms),
        "jobs.week" => week(args, ctx, &io, &terms),
        "jobs.plan" => plan(args, ctx, &io, &terms),
        _ => None,
    }
}

/// `machine.guard("jobs")` passes (as `rust19::personal`).
fn personal(ctx: &Ctx) -> bool {
    read_map_yaml(&ctx.root.join("machine.yaml")).is_some()
        && careerbrew_setup::machine::role().is_ok_and(|role| role != "corporate")
}

struct Io<'a> {
    ctx: &'a careerbrew_vault::transfer::Context,
    root: PathBuf,
}

impl Io<'_> {
    fn store(&self) -> careerbrew_vault::store::Store<'_> {
        self.ctx.store()
    }

    /// `paths.sub("jobs", name)`: the parent folder is made even for a read.
    fn jobs(&self, name: &str) -> Option<PathBuf> {
        let dir = self.root.join("jobs");
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir.join(name))
    }

    fn read_json(&self, path: &Path) -> Option<Canon> {
        self.ctx
            .store()
            .read_json(path, Canon::Map(Vec::new()), true)
            .ok()
    }

    fn read_jsonl(&self, path: &Path) -> Option<Vec<Canon>> {
        self.ctx.store().read_jsonl(path, true).ok()
    }
}

// ---------- values: JSON and Python number spellings ----------

#[derive(Clone, Debug)]
enum J {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<J>),
    Map(Vec<(String, J)>),
}

impl J {
    fn num(&self) -> f64 {
        match self {
            J::Int(n) => *n as f64,
            J::Float(x) => *x,
            _ => 0.0,
        }
    }

    fn str(text: &str) -> J {
        J::Str(text.to_owned())
    }

    fn map(pairs: Vec<(&str, J)>) -> J {
        J::Map(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Map(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn canon(&self) -> Canon {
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
fn float_repr(value: f64) -> Option<String> {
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
fn dump(value: &J, indent: Option<usize>, level: usize, out: &mut String) -> Option<()> {
    match value {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Int(n) => out.push_str(&n.to_string()),
        J::Float(x) => out.push_str(&float_repr(*x)?),
        J::Str(s) => {
            if !s.bytes().all(|b| (b' '..=b'~').contains(&b)) {
                return None;
            }
            crate::render::py_string(s, out);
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
                crate::render::py_string(key, out);
                out.push_str(": ");
                dump(item, indent, level + 1, out)?;
            }
            close(out, indent, level);
            out.push('}');
        }
    }
    Some(())
}

fn sep(out: &mut String, indent: Option<usize>, level: usize, comma: bool) {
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

fn close(out: &mut String, indent: Option<usize>, level: usize) {
    if let Some(n) = indent {
        out.push('\n');
        out.push_str(&" ".repeat(n * level));
    }
}

fn dumps(value: &J, indent: Option<usize>) -> Option<String> {
    let mut out = String::new();
    dump(value, indent, 0, &mut out)?;
    Some(out)
}

/// Python `round(x, n)` on a float: the exact binary value, ties to even.
pub(crate) fn py_round(x: f64, n: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let text = format!("{:.1100}", x.abs());
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().take(n)).collect();
    let next = frac.as_bytes().get(n).copied().unwrap_or(b'0');
    let rest_nonzero = frac.bytes().skip(n + 1).any(|b| b != b'0');
    let last_odd = digits.last().is_some_and(|d| (d - b'0') % 2 == 1);
    let up = next > b'5' || (next == b'5' && (rest_nonzero || last_odd));
    if up {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let split = digits.len() - n;
    let mut s = String::from_utf8(digits[..split].to_vec()).unwrap_or_default();
    if n > 0 {
        s.push('.');
        s.push_str(std::str::from_utf8(&digits[split..]).unwrap_or("0"));
    }
    let value: f64 = s.parse().unwrap_or(0.0);
    if x.is_sign_negative() {
        -value
    } else {
        value
    }
}

/// `f"{x:g}"` for values whose exponent is in -4..6; None otherwise.
fn fmt_g(x: f64) -> Option<String> {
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

/// `f"{x:+.1f}"`.
fn fmt_signed(x: f64) -> String {
    format!("{x:+.1}")
}

/// `round(sum(values), n)`: Python's `sum` of nothing is the int 0.
fn sum_round(values: impl Iterator<Item = f64>, n: usize) -> J {
    let mut total: Option<f64> = None;
    for v in values {
        total = Some(total.unwrap_or(0.0) + v);
    }
    match total {
        None => J::Int(0),
        Some(t) => J::Float(py_round(t, n)),
    }
}

// ---------- dates (days since 1970-01-01) ----------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil(z: i64) -> String {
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
fn day_number(text: &str) -> Option<i64> {
    let y = text.get(0..4)?.parse().ok()?;
    let m = text.get(5..7)?.parse().ok()?;
    let d = text.get(8..10)?.parse().ok()?;
    Some(days_from_civil(y, m, d))
}

enum Parsed2 {
    Day(i64),
    /// Python raises: skip the value.
    Bad,
}

/// `date.fromisoformat(text)`: None when Python might parse a form this
/// module does not (refuse).
fn py_day(text: &str) -> Option<Parsed2> {
    match when::date(text) {
        Ok(_) => Some(Parsed2::Day(day_number(text)?)),
        Err(e) if e == "not a calendar date" => Some(Parsed2::Bad),
        // Python also reads compact and week forms (`20261130`,
        // `2026-W48-1`): any text of that length refuses.
        Err(_) if (7..=10).contains(&text.len()) => None,
        Err(_) => Some(Parsed2::Bad),
    }
}

fn today(ctx: &Ctx) -> Option<i64> {
    let now = py_now(ctx)?;
    let local = when::into(&now, when::zone(&zone_name(ctx)?).ok()?);
    day_number(&when::iso_seconds(&local)[..10])
}

/// `_local_day(stamp)`: the local day of a stored time, None-in-Python as
/// `Some(None)`, a form this module does not read as None (refuse).
fn local_day(ctx: &Ctx, value: Option<&Canon>) -> Option<Option<i64>> {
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
    let zone = when::zone(&zone_name(ctx)?).ok()?;
    let at = match offset {
        Some(offset) => when::fixed(naive, offset),
        None => when::attach(naive, zone),
    };
    let local = when::into(&at, zone);
    Some(Some(day_number(&when::iso_seconds(&local)[..10])?))
}

// ---------- settings and stored rows ----------

struct Settings {
    started: Option<i64>,
    baseline_hours: f64,
    baseline_weeks: f64,
    cap_hours_week: f64,
    hours_per_week: f64,
}

fn falsy(value: &Canon) -> bool {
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

fn int_f64(n: &impl ToString) -> Option<f64> {
    let n: i64 = n.to_string().parse().ok()?;
    if n.unsigned_abs() > (1u64 << 53) {
        return None;
    }
    Some(n as f64)
}

fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(s) if s == key))
        .map(|(_, v)| v)
}

fn settings(io: &Io) -> Option<Settings> {
    let raw = io.read_json(&io.jobs("search.json")?)?;
    let pairs = match raw {
        Canon::Map(pairs) => pairs,
        _ => Vec::new(),
    };
    // The Python handler validates and preserves aggregate historical counts.
    if get(&pairs, "baseline_funnel").is_some() {
        return None;
    }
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
    })
}

/// One owner-log row: its day (None when Python skips the day) and hours.
struct LogRow {
    day: Option<i64>,
    hours: f64,
}

fn log_rows(io: &Io) -> Option<Vec<LogRow>> {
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
            _ => return None,
        };
        if (0.05..=16.0).contains(&hours) {
            out.push(LogRow { day, hours });
        }
    }
    Some(out)
}

struct App {
    day: Option<i64>,
    stage: Option<String>,
    company: String,
}

fn applications(ctx: &Ctx, io: &Io) -> Option<Vec<App>> {
    let mut out = Vec::new();
    for row in io.read_jsonl(&io.jobs("applications.jsonl")?)? {
        let Canon::Map(pairs) = row else {
            return None;
        };
        let day = local_day(ctx, get(&pairs, "at"))?;
        let stage = match get(&pairs, "stage") {
            Some(Canon::Str(s)) => Some(s.clone()),
            _ => None,
        };
        let company = match get(&pairs, "company") {
            None => String::new(),
            Some(v) if falsy(v) => String::new(),
            Some(Canon::Str(s)) if s.is_ascii() => company_key(s),
            _ => return None,
        };
        out.push(App {
            day,
            stage,
            company,
        });
    }
    Some(out)
}

/// Legal forms `strategy.company_key` drops from the end of a name.
const LEGAL: &[&str] = &[
    "inc",
    "incorporated",
    "llc",
    "ltd",
    "limited",
    "corp",
    "corporation",
    "co",
    "company",
    "gmbh",
    "ag",
    "sa",
    "plc",
    "bv",
    "oy",
    "ab",
    "pty",
];

/// `strategy.company_key` for an ASCII name: lowercased, spaces folded, a
/// trailing legal form dropped ("Acme Inc." is "acme").
pub(super) fn company_key(name: &str) -> String {
    let mut key = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
        .trim_end_matches('.')
        .to_string();
    loop {
        let short = drop_legal(&key)
            .trim_end_matches([' ', ',', '.'])
            .to_string();
        if short.is_empty() || short == key {
            return key;
        }
        key = short;
    }
}

/// `_LEGAL.sub("", key)`: `[\s,]+(legal form)\.?$` removed once.
fn drop_legal(key: &str) -> &str {
    let bare = key.strip_suffix('.').unwrap_or(key);
    for form in LEGAL {
        if let Some(head) = bare.strip_suffix(form) {
            let kept = head.trim_end_matches([' ', ',']);
            if kept.len() < head.len() {
                return kept;
            }
        }
    }
    key
}

/// Career-ops prefers the tracker under data/ over the legacy path.
pub(super) fn tracker_paths(ctx: &Ctx) -> [PathBuf; 2] {
    let dir = ctx.root.join("career-ops");
    [
        dir.join("data/applications.md"),
        dir.join("applications.md"),
    ]
}

/// A folder with a career-ops tracker: its rows join the funnel through
/// `career_ops.applications`, which stays Python.
fn tracker_blank(ctx: &Ctx) -> Option<()> {
    for file in tracker_paths(ctx) {
        if file.exists() {
            return None;
        }
    }
    Some(())
}

/// `funnel(since, before)`: companies that reached each stage.
fn funnel(apps: &[App], since: Option<i64>, before: Option<i64>) -> [i64; 4] {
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
fn first_reached(apps: &[App], since: i64) -> Vec<[Option<i64>; 4]> {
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
fn week_funnel(first: &[[Option<i64>; 4]], lo: i64, hi: i64) -> [i64; 4] {
    let mut out = [0i64; 4];
    for days in first {
        for (i, d) in days.iter().enumerate() {
            out[i] += i64::from(d.is_some_and(|d| lo <= d && d < hi));
        }
    }
    out
}

fn funnel_json(f: [i64; 4]) -> J {
    J::map(FUNNEL.iter().zip(f).map(|(k, v)| (*k, J::Int(v))).collect())
}

/// A folder with any tutor file or a teach log: the tutor clocks and the
/// lesson clock stay Python.
fn tutor_blank(ctx: &Ctx) -> Option<()> {
    if ctx.root.join("teach/steps.jsonl").exists() {
        return None;
    }
    let dir = ctx.root.join("tutor");
    if !dir.exists() {
        return Some(());
    }
    if !dir.is_dir() || std::fs::read_dir(&dir).ok()?.next().is_some() {
        return None;
    }
    Some(())
}

/// A folder with a saved job-switch plan: its target comes from
/// `center.switch`, which stays Python.
fn switch_blank(ctx: &Ctx) -> Option<()> {
    let dir = ctx.root.join("out").join("reports");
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
fn started(s: &Settings, rows: &[LogRow], today: i64) -> i64 {
    if let Some(d) = s.started {
        return d;
    }
    rows.iter().filter_map(|r| r.day).fold(today, i64::min)
}

fn ratio(n: i64, d: i64) -> f64 {
    if d == 0 {
        0.0
    } else {
        py_round(n as f64 / d as f64, 3)
    }
}

fn pct(value: f64, base: f64) -> f64 {
    if base == 0.0 {
        0.0
    } else {
        py_round((value - base) / base * 100.0, 1)
    }
}

/// `search.compute()` with empty tutor clocks.
fn compute(ctx: &Ctx, io: &Io) -> Option<J> {
    tutor_blank(ctx)?;
    switch_blank(ctx)?;
    tracker_blank(ctx)?;
    let s = settings(io)?;
    let today = today(ctx)?;
    let logs = log_rows(io)?;
    let since = started(&s, &logs, today);
    let rows: Vec<(i64, f64)> = logs
        .iter()
        .filter_map(|r| Some((r.day?, r.hours)))
        .filter(|(d, _)| *d >= since && *d <= today)
        .collect();
    let total = sum_round(rows.iter().map(|r| r.1), 2);
    let week = sum_round(rows.iter().filter(|r| r.0 > today - 7).map(|r| r.1), 2);
    let apps = applications(ctx, io)?;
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
        ("drill-score", J::Float(0.0)),
        ("card-retention", J::Float(0.0)),
    ]);
    let (bh, bw) = (s.baseline_hours, s.baseline_weeks);
    let has_offer = offer_day.is_some();
    let target_weeks = py_round(bw / TARGET_FACTOR, 1);
    let pivot_weeks = py_round(bw / PIVOT_FACTOR, 1);
    let target_hours = py_round(bh / TARGET_FACTOR, 1);
    let pivot_hours = py_round(bh / PIVOT_FACTOR, 1);
    let whole = &week_hours[..week_hours.len().saturating_sub(1)];
    let over: Vec<bool> = whole.iter().map(|h| *h > s.cap_hours_week).collect();
    let hours = total.num();
    let rules = [
        ("over-cap", 1, format!("two weeks in a row over {} h: cut scope, do not add hours", fmt_g(s.cap_hours_week)?), over.windows(2).any(|w| w[0] && w[1])),
        ("few-screens", 6, "by week 6, 10+ applications but under 1 screen per 5: change positioning or ask for referrals".into(), n_weeks >= 6 && f[0] >= 10 && f[1] * 5 < f[0]),
        ("no-onsite", 10, "by week 10, no onsite: change the target list or the loop prep".into(), n_weeks >= 10 && f[2] == 0),
        ("past-target", target_weeks as i64 + 1, format!("past week {} with no offer: the 3x target is missed", fmt_g(target_weeks)?), !has_offer && weeks_elapsed > target_weeks),
        ("past-pivot", pivot_weeks as i64 + 1, format!("past week {} with no offer: under 2x better, pivot the approach", fmt_g(pivot_weeks)?), !has_offer && weeks_elapsed > pivot_weeks),
        ("past-target-hours", 1, format!("over {} h with no offer: the 3x hours target is missed", fmt_g(target_hours)?), !has_offer && hours > target_hours),
        ("past-pivot-hours", 1, format!("over {} h with no offer: under 2x better, pivot the approach", fmt_g(pivot_hours)?), !has_offer && hours > pivot_hours),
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
    let comparison = |base: J, target: f64, pivot: f64, line: &str| {
        J::map(vec![
            ("baseline", base),
            ("target", J::Float(target)),
            ("pivot", J::Float(pivot)),
            ("line", J::str(line)),
        ])
    };
    let cost = comparison(
        J::Float(bh),
        py_round(bh / TARGET_FACTOR, 1),
        py_round(bh / PIVOT_FACTOR, 1),
        "past-pivot-hours",
    );
    let mut comparisons = vec![
        ("hours-total", cost.clone()),
        ("hours-per-offer", cost),
        (
            "weeks-to-offer",
            comparison(
                J::Float(bw),
                py_round(bw / TARGET_FACTOR, 1),
                py_round(bw / PIVOT_FACTOR, 1),
                "past-pivot",
            ),
        ),
        (
            "hours-week",
            comparison(
                J::Float(py_round(bh / bw, 3)),
                s.hours_per_week,
                s.cap_hours_week,
                "over-cap",
            ),
        ),
    ];
    let prior = funnel(&apps, None, Some(since.min(before)));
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
        let base = index
            .filter(|&i| prior[i] > 0)
            .map_or(J::Null, |i| J::Float(ratio(prior[i + 1], prior[i])));
        let mut measure = comparison(base, target, pivot, id);
        if let J::Map(fields) = &mut measure {
            fields.push(("samples".into(), J::Int(index.map_or(0, |i| f[i]))));
        }
        comparisons.push((name, measure));
        if id != "few-screens" {
            let crossed =
                n_weeks >= 6 && index.is_some_and(|i| f[i] > 0 && ratio(f[i + 1], f[i]) < pivot);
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
            J::Float(pct(v, bh))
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
                ("plan", J::Float(s.hours_per_week)),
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
                ("target_hours", J::Float(py_round(bh / TARGET_FACTOR, 1))),
                ("target_weeks", J::Float(py_round(bw / TARGET_FACTOR, 1))),
                ("target_source", J::str("factor")),
                ("pivot_hours", J::Float(py_round(bh / PIVOT_FACTOR, 1))),
                ("pivot_weeks", J::Float(py_round(bw / PIVOT_FACTOR, 1))),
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
                ("log", total.clone()),
                ("cards", J::Int(0)),
                ("drills", J::Int(0)),
                ("exercises", J::Int(0)),
                ("lessons", J::Int(0)),
            ]),
        ),
        ("weeks", J::List(weeks)),
        ("lines", J::List(lines)),
        ("status", J::str(status)),
    ]))
}

// ---------- events ----------

/// `events.emit(event, **fields)` with number fields (`json.dumps` of the
/// sorted row).
fn emit(ctx: &Ctx, event: &str, fields: Vec<(&str, J)>) -> Option<()> {
    use std::io::Write;
    if !ctx.env.caps.events_on {
        return Some(());
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut row = vec![
        ("event", J::str(event)),
        ("ts", J::Str(crate::events::stamp(secs))),
        ("v", J::str(crate::events::version())),
    ];
    row.extend(fields);
    let line = dumps(&J::map(row), None)? + "\n";
    let logs = ctx.root.join("logs");
    std::fs::create_dir_all(&logs).ok()?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
        .ok()?;
    file.write_all(line.as_bytes()).ok()
}

// ---------- commands ----------

/// `float(text)` for a plain decimal CLI value in [low, high]; None refuses.
fn number(text: Option<&str>, low: f64, high: f64) -> Option<Option<f64>> {
    let Some(text) = text else {
        return Some(None);
    };
    let (int, frac) = text.split_once('.').unwrap_or((text, "0"));
    let digits = |s: &str| !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(int) || !digits(frac) {
        return None;
    }
    let n: f64 = text.parse().ok()?;
    if !(low..=high).contains(&n) {
        return None;
    }
    float_repr(n)?;
    Some(Some(n))
}

/// A `--date` value: None refuses (a bad date is an error in Python).
fn arg_day(text: Option<&str>, today: i64) -> Option<i64> {
    match text {
        None => Some(today),
        Some(t) => match py_day(t)? {
            Parsed2::Day(d) => Some(d),
            Parsed2::Bad => None,
        },
    }
}

/// The new settings `search.start` writes (validated, nothing written).
struct Start {
    settings: Settings,
    started: i64,
}

fn start_values(
    ctx: &Ctx,
    io: &Io,
    day: Option<&str>,
    bh: Option<&str>,
    bw: Option<&str>,
    hpw: Option<&str>,
) -> Option<Start> {
    let today = today(ctx)?;
    let cur = settings(io)?;
    // Without `--date`, a start already set stays (issue 827).
    let started = match (day, cur.started) {
        (None, Some(d)) => d,
        _ => arg_day(day, today)?,
    };
    // A start in the future is refused (issue 399); Python prints the refusal.
    if day.is_some() && started > today {
        return None;
    }
    let bh = number(bh, 1.0, 5000.0)?.unwrap_or(cur.baseline_hours);
    let bw = number(bw, 1.0, 260.0)?.unwrap_or(cur.baseline_weeks);
    let pace = number(hpw, 0.5, MAX_HOURS_PER_WEEK)?;
    let cap = pace.map_or(cur.cap_hours_week, |hours| CAP_HOURS_WEEK.max(hours));
    let hpw = pace.unwrap_or(cur.hours_per_week);
    for value in [bh, bw, hpw, cap] {
        float_repr(value)?;
        fmt_g(value)?;
    }
    Some(Start {
        settings: Settings {
            started: Some(started),
            baseline_hours: bh,
            baseline_weeks: bw,
            cap_hours_week: cap,
            hours_per_week: hpw,
        },
        started,
    })
}

/// Writes the settings and emits `search.start`.
fn write_start(ctx: &Ctx, io: &Io, s: &Start) -> Option<()> {
    let st = &s.settings;
    let value = J::map(vec![
        ("started", J::Str(civil(s.started))),
        ("baseline_hours", J::Float(st.baseline_hours)),
        ("baseline_weeks", J::Float(st.baseline_weeks)),
        ("cap_hours_week", J::Float(st.cap_hours_week)),
        ("hours_per_week", J::Float(st.hours_per_week)),
    ]);
    io.store()
        .write_json(&io.jobs("search.json")?, &value.canon())
        .ok()?;
    emit(
        ctx,
        "search.start",
        vec![
            ("action", J::str("start")),
            ("baseline_hours", J::Float(st.baseline_hours)),
            ("baseline_weeks", J::Float(st.baseline_weeks)),
            ("hours_per_week", J::Float(st.hours_per_week)),
        ],
    )
}

fn search_start(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    if args.text("baseline_funnel").is_some() {
        return None;
    }
    let kept = args.text("date").is_none() && settings(io)?.started.is_some();
    let s = start_values(
        ctx,
        io,
        args.text("date"),
        args.text("baseline_hours"),
        args.text("baseline_weeks"),
        args.text("hours_per_week"),
    )?;
    let st = &s.settings;
    let head = if kept {
        format!(
            "search start kept {} (move it with --date)",
            civil(s.started)
        )
    } else {
        format!("search started {}", civil(s.started))
    };
    let line = format!(
        "{head}: baseline {} h over {} weeks; plan {} h a week (cap {})\n",
        fmt_g(st.baseline_hours)?,
        fmt_g(st.baseline_weeks)?,
        fmt_g(st.hours_per_week)?,
        fmt_g(st.cap_hours_week)?,
    );
    write_start(ctx, io, &s)?;
    ok(line, 0)
}

fn hours(args: &Parsed, ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let kind = args.text("kind").unwrap_or("other");
    if !KINDS.contains(&kind) {
        return None;
    }
    let h = number(Some(args.text("hours")?), 0.05, 16.0)??;
    let h = py_round(h, 2);
    let day = arg_day(args.text("date"), today(ctx)?)?;
    // A day before a set start prints a note (issue 767), which stays Python.
    if settings(io)?.started.is_some_and(|s| day < s) {
        return None;
    }
    let day = civil(day);
    let at = when::iso_seconds(&py_now_utc(ctx)?);
    let line = format!("logged {} h {kind} on {day}\n", fmt_g(h)?);
    float_repr(h)?;
    let row = J::map(vec![
        ("day", J::Str(day)),
        ("hours", J::Float(h)),
        ("kind", J::str(kind)),
        ("at", J::Str(at)),
    ]);
    let path = io.jobs("search-hours.jsonl")?;
    io.store().append_jsonl(&path, &[row.canon()]).ok()?;
    emit(
        ctx,
        "search.hours",
        vec![("action", J::str("add")), ("hours", J::Float(h))],
    )?;
    ok(line, 0)
}

fn metric(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    let name = args.text("name")?;
    let &(_, unit, what) = METRICS.iter().find(|m| m.0 == name)?;
    let data = compute(ctx, io)?;
    let value = data.get("values")?.get(name)?.num();
    let change = data
        .get("change_pct")?
        .get(name)
        .cloned()
        .unwrap_or(J::Null);
    if args.flag("json") {
        let out = J::map(vec![
            ("metric", J::str(name)),
            ("value", J::Float(value)),
            ("unit", J::str(unit)),
            ("comparison", data.get("comparisons")?.get(name)?.clone()),
            ("baseline", data.get("baseline")?.clone()),
            ("change_pct", change),
            ("started", data.get("started")?.clone()),
        ]);
        return ok(dumps(&out, None)? + "\n", 0);
    }
    let suffix = match change {
        J::Float(c) => format!("; {}% against the baseline", fmt_signed(c)),
        _ => String::new(),
    };
    let label = super::say_text(&format!("{name}: {what}{suffix}"), terms);
    ok(format!("{label}{}\n", fmt_g(value)?), 0)
}

/// Ends a command with its run page (`report.finish`); `steps` are the
/// lines printed when `run_pages` is off (`cli.run_say`).
fn finish_page(
    ctx: &Ctx,
    pages: run_page::Pages,
    run: &run_page::Run,
    mut stdout: String,
    steps: &[String],
    terms: &[String],
) -> Option<Outcome> {
    if !pages.on() {
        stdout.extend(steps.iter().map(|line| super::say_text(line, terms)));
    }
    let done = pages.finish(run, terms)?;
    stdout.push_str(&done.stdout);
    if let Some(e) = done.event {
        emit(
            ctx,
            "report.write",
            vec![
                ("command", J::str(e.command)),
                ("status", J::str(e.status)),
                ("done", J::Int(e.done)),
                ("blockers", J::Int(e.blockers)),
                ("next", J::Int(e.next)),
            ],
        )?;
    }
    ok(stdout, 0)
}

/// `f"{x}"` of a number Python holds as an int or a float.
fn py_str(value: &J) -> Option<String> {
    match value {
        J::Int(n) => Some(n.to_string()),
        J::Float(x) => float_repr(*x),
        J::Str(s) => Some(s.clone()),
        _ => None,
    }
}

/// The value at `data[a][b]`; None refuses.
fn at<'a>(data: &'a J, path: &[&str]) -> Option<&'a J> {
    path.iter().try_fold(data, |value, key| value.get(key))
}

/// `jobs.search.RATIO_LIMITS`, in order.
const RATIOS: [&str; 5] = [
    "applied-to-screen",
    "screen-to-onsite",
    "onsite-to-offer",
    "drill-score",
    "card-retention",
];

/// `jobs.search.comparison_text`.
fn comparison_text(name: &str, data: &J) -> Option<String> {
    let row = at(data, &["comparisons", name])?;
    let number = |key: &str| fmt_g(row.get(key)?.num());
    let baseline = match row.get("baseline")? {
        J::Null => "unknown".to_owned(),
        value => fmt_g(value.num())?,
    };
    let mut value = if matches!(row.get("samples"), Some(J::Int(0))) {
        "no observations".to_owned()
    } else {
        fmt_g(at(data, &["values", name])?.num())?
    };
    if name == "hours-week" && matches!(at(data, &["change_pct", name])?, J::Null) {
        value.push_str(" so far (weekly comparison starts on day seven)");
    }
    Some(format!(
        "{name:<18} {value} (baseline {baseline}, target {}, pivot {})",
        number("target")?,
        number("pivot")?
    ))
}

/// `runs.search_week`.
fn week_page(data: &J) -> Option<run_page::Run> {
    let value = |name: &str| at(data, &["values", name]);
    let shown = |name: &str| py_str(value(name)?);
    let percent = |name: &str| Some(format!("{:.0}%", value(name)?.num() * 100.0));
    let base = |name: &str| fmt_g(at(data, &["baseline", name])?.num());
    let change = |name: &str| match at(data, &["change_pct", name])? {
        J::Null => Some(None),
        v => Some(Some(fmt_signed(v.num()))),
    };
    let used = |name: &str| fmt_g(at(data, &["used_pct", name])?.num());
    let versus = |metric: &str, key: &str| {
        Some(match change(metric)? {
            Some(pct) => format!("{pct}% against the baseline"),
            None => format!("no offer yet: {}% of the baseline's {key} used", used(key)?),
        })
    };
    let hours_vs = versus("hours-per-offer", "hours")?;
    let weeks_vs = versus("weeks-to-offer", "weeks")?;
    let offers = py_str(data.get("offers")?)?;
    let item = |label: String, id: &str, evidence: String| run_page::Item {
        label,
        id: id.into(),
        evidence,
        ..Default::default()
    };
    let mut done = vec![
        item(
            format!(
                "Hours so far: {} (baseline {} per offer, target {}, pivot over {})",
                shown("hours-total")?,
                base("hours")?,
                base("target_hours")?,
                base("pivot_hours")?
            ),
            "hours",
            format!(
                "hours per offer {} ({hours_vs}); {offers} offer(s)",
                shown("hours-per-offer")?
            ),
        ),
        item(
            format!(
                "Weeks so far: {} (baseline {}, target {}, pivot over {})",
                shown("weeks-to-offer")?,
                base("weeks")?,
                base("target_weeks")?,
                base("pivot_weeks")?
            ),
            "weeks",
            weeks_vs.clone(),
        ),
    ];
    let per_week = at(data, &["baseline", "hours"])?.num() / at(data, &["baseline", "weeks"])?.num();
    done.push(item(
        format!(
            "This week: {} h (plan {}, cap {})",
            shown("hours-week")?,
            fmt_g(at(data, &["pace", "plan"])?.num())?,
            fmt_g(at(data, &["pace", "cap"])?.num())?
        ),
        "pace",
        match change("hours-week")? {
            None => "Weekly comparison starts after seven search days".into(),
            Some(pct) => format!("{pct}% against the baseline's {per_week:.1} h a week"),
        },
    ));
    let funnel = |key: &str| py_str(at(data, &["funnel", key])?);
    done.push(item(
        format!(
            "Funnel: {} applied, {} screen, {} onsite, {} offer",
            funnel("applied")?,
            funnel("screen")?,
            funnel("onsite")?,
            funnel("offer")?
        ),
        "funnel",
        format!(
            "applied to screen {}, screen to onsite {}, onsite to offer {}",
            percent("applied-to-screen")?,
            percent("screen-to-onsite")?,
            percent("onsite-to-offer")?
        ),
    ));
    done.push(run_page::Item {
        label: format!(
            "Practice: drill score {} (14 days), card retention {} (30 days)",
            percent("drill-score")?,
            percent("card-retention")?
        ),
        id: "practice".into(),
        command: "careerbrew drill progress".into(),
        ..Default::default()
    });
    for name in RATIOS {
        done.push(item(comparison_text(name, data)?, name, String::new()));
    }
    let (J::List(weeks), J::List(lines)) = (data.get("weeks")?, data.get("lines")?) else {
        return None;
    };
    let columns = [
        "week", "from", "hours", "applied", "screen", "onsite", "offer",
    ];
    let rows = weeks
        .iter()
        .map(|w| columns.iter().map(|k| py_str(w.get(k)?)).collect())
        .collect::<Option<Vec<Vec<String>>>>()?;
    let mut blockers = Vec::new();
    for line in lines {
        if matches!(line.get("tripped")?, J::Bool(true)) {
            let id = py_str(line.get("id")?)?;
            blockers.push(run_page::Item {
                label: format!("Pivot line crossed: {id}"),
                id: format!("line-{id}"),
                why: py_str(line.get("rule")?)?,
                command: "careerbrew jobs plan".into(),
                ..Default::default()
            });
        }
    }
    let next_item = |label: &str, id: &str, command: &str| run_page::Item {
        label: label.into(),
        id: id.into(),
        command: command.into(),
        ..Default::default()
    };
    let mut next = Vec::new();
    if matches!(data.get("set")?, J::Bool(false)) {
        next.push(next_item(
            "Start the search clock (it sets week 1)",
            "start",
            "careerbrew jobs search-start --date YYYY-MM-DD",
        ));
    }
    next.push(next_item(
        "Log hours careerbrew did not time",
        "log-hours",
        "careerbrew jobs hours <hours> --kind apply",
    ));
    next.push(next_item(
        "Log each application stage",
        "log-stage",
        "careerbrew jobs log <company> <tier> <stage>",
    ));
    let total = value("hours-total")?;
    let count = |name: &'static str, shown: String, json: String| run_page::Count {
        name,
        shown,
        json,
    };
    let whole = |name: &'static str, n: usize| count(name, n.to_string(), n.to_string());
    let counts = vec![
        whole("weeks", weeks.len()),
        count(
            "hours",
            match total {
                J::Float(x) => fmt_g(*x)?,
                other => py_str(other)?,
            },
            py_str(total)?,
        ),
        count("offers", offers.clone(), offers.clone()),
        whole("lines_crossed", blockers.len()),
    ];
    let headline = format!(
        "job search week {}: {} h, {offers} offer(s); {hours_vs}; {weeks_vs}; status {}",
        weeks.len(),
        py_str(total)?,
        py_str(data.get("status")?)?
    );
    Some(run_page::Run {
        run: "job-search-week",
        title: "Job search: this week against the last search",
        done,
        blockers,
        next,
        counts,
        commands: &["careerbrew jobs week"],
        tables: vec![run_page::Table {
            title: "Weekly activity",
            headers: &[
                "Week",
                "From",
                "Logged hours",
                "Applied",
                "Screens",
                "Onsites",
                "Offers",
            ],
            rows,
        }],
        page_headline: headline.clone(),
        headline,
    })
}

fn week(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    let data = compute(ctx, io)?;
    let (text, page) = if args.flag("json") {
        (dumps(&data, Some(1))? + "\n", None)
    } else {
        let J::Map(values) = data.get("values")? else {
            return None;
        };
        let steps = values
            .iter()
            .map(|(name, _)| comparison_text(name, &data))
            .collect::<Option<Vec<_>>>()?;
        let page = (run_page::open(ctx)?, week_page(&data)?, steps);
        (String::new(), Some(page))
    };
    let f = data.get("funnel")?;
    let count = |k: &str| f.get(k).cloned().unwrap_or(J::Int(0));
    let weeks = match data.get("weeks")? {
        J::List(w) => w.len() as i64,
        _ => return None,
    };
    let crossed = match data.get("lines")? {
        J::List(lines) => lines
            .iter()
            .filter(|l| matches!(l.get("tripped"), Some(J::Bool(true))))
            .count() as i64,
        _ => return None,
    };
    emit(
        ctx,
        "search.week",
        vec![
            ("action", J::str("show")),
            ("hours", data.get("values")?.get("hours-total")?.clone()),
            ("weeks", J::Int(weeks)),
            ("offers", data.get("offers")?.clone()),
            ("applied", count("applied")),
            ("screen", count("screen")),
            ("onsite", count("onsite")),
            ("lines", J::Int(crossed)),
        ],
    )?;
    match page {
        Some((pages, run, steps)) => finish_page(ctx, pages, &run, text, &steps, terms),
        None => ok(text, 0),
    }
}

/// One planned week as `runs.search_plan` and the step lines read it.
struct Week {
    n: i64,
    from: String,
    to: String,
    phase: &'static str,
    outcome: &'static str,
    hours: f64,
    steps: Vec<&'static Block>,
}

/// `runs.search_plan` (`started` is the week-1 day; a preview saves nothing).
fn plan_page(
    weeks: &[Week],
    started: i64,
    total: f64,
    max: f64,
    change: (f64, f64),
    preview: bool,
) -> Option<run_page::Run> {
    let mut rows = Vec::new();
    for w in weeks {
        let steps = w
            .steps
            .iter()
            .map(|(h, d, c)| Some(format!("{d} ({} h: {c})", fmt_g(*h)?)))
            .collect::<Option<Vec<_>>>()?;
        rows.push(vec![
            w.n.to_string(),
            format!("{} to {}", w.from, w.to),
            w.phase.to_owned(),
            fmt_g(w.hours)?,
            w.outcome.to_owned(),
            steps.join("; "),
        ]);
    }
    let mut next: Vec<run_page::Item> = weeks
        .first()?
        .steps
        .iter()
        .enumerate()
        .map(|(i, (_, d, c))| run_page::Item {
            label: (*d).into(),
            id: format!("step-{}", i + 1),
            command: (*c).into(),
            ..Default::default()
        })
        .collect();
    next.truncate(12);
    let (hours_pct, weeks_pct) = change;
    let day = civil(started);
    let tail = format!(
        ": {} weeks ({}%), {} h ({}%) against the baseline; at most {} h a week",
        weeks.len(),
        fmt_signed(weeks_pct),
        fmt_g(total)?,
        fmt_signed(hours_pct),
        fmt_g(max)?
    );
    let date = chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d").ok()?;
    let words = format!("{} {}", date.format("%a %b"), date.format("%-d"));
    let mut headline = format!("job search plan from {day}{tail}");
    let mut page_headline = format!("job search plan from {words}{tail}");
    if preview {
        headline = format!("preview, nothing saved: {headline}");
        page_headline = format!("preview, nothing saved: {page_headline}");
        next.insert(
            0,
            run_page::Item {
                label: "Save the plan and start the search clock on week 1's Monday".into(),
                id: "start".into(),
                command: "careerbrew jobs plan --start <YYYY-MM-DD>".into(),
                ..Default::default()
            },
        );
    }
    let count = |name: &'static str, shown: String, json: String| run_page::Count {
        name,
        shown,
        json,
    };
    Some(run_page::Run {
        run: "job-search-plan",
        title: "Job search plan",
        done: Vec::new(),
        blockers: Vec::new(),
        next,
        counts: vec![
            count("weeks", weeks.len().to_string(), weeks.len().to_string()),
            count("hours", fmt_g(total)?, float_repr(total)?),
            count("max_week_hours", fmt_g(max)?, float_repr(max)?),
        ],
        commands: &["careerbrew jobs plan", "careerbrew jobs week"],
        tables: vec![run_page::Table {
            title: "Planned weeks",
            headers: &["Week", "Dates", "Phase", "Planned hours", "Goal", "Steps"],
            rows,
        }],
        headline,
        page_headline,
    })
}

fn plan(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    switch_blank(ctx)?;
    if io.jobs("preferences-2027.yaml")?.try_exists().ok()? {
        return None;
    }
    let preferences = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    if preferences.contains_key("jobs_weakest_first")
        || preferences.contains_key("jobs_last_funnel")
    {
        return None; // Python allocates the configured practice time before writing the plan.
    }
    let cur = settings(io)?;
    // `start()` runs with `--start`. With no start day set yet the plan is a
    // preview that saves nothing (issue 764) and begins today.
    let start = match args.text("start") {
        Some(day) => Some(start_values(ctx, io, Some(day), None, None, None)?),
        None => None,
    };
    let preview = start.is_none() && cur.started.is_none();
    let s = start.as_ref().map_or(&cur, |st| &st.settings);
    let since = match &start {
        Some(st) => st.started,
        None => match cur.started {
            Some(day) => day,
            None => today(ctx)?,
        },
    };
    let mut planned = Vec::new();
    let mut weeks = Vec::new();
    let mut week_hours = Vec::new();
    for (lo_week, hi_week, phase, outcome, steps) in PHASES {
        for n in *lo_week..=*hi_week {
            let blocks: Vec<&Block> = steps.iter().chain(DAILY.iter()).collect();
            let hours = py_round(blocks.iter().fold(0.0, |a, b| a + b.0), 2);
            week_hours.push(hours);
            let lo = since + 7 * (n - 1);
            planned.push(Week {
                n,
                from: civil(lo),
                to: civil(lo + 6),
                phase,
                outcome,
                hours,
                steps: blocks.clone(),
            });
            weeks.push(J::map(vec![
                ("week", J::Int(n)),
                ("from", J::Str(civil(lo))),
                ("to", J::Str(civil(lo + 6))),
                ("phase", J::str(phase)),
                ("outcome", J::str(outcome)),
                ("hours", J::Float(hours)),
                (
                    "steps",
                    J::List(
                        blocks
                            .iter()
                            .map(|(h, d, c)| {
                                J::map(vec![
                                    ("hours", J::Float(*h)),
                                    ("do", J::str(d)),
                                    ("command", J::str(c)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]));
        }
    }
    let total = py_round(week_hours.iter().fold(0.0, |a, b| a + b), 1);
    let max = week_hours.iter().copied().fold(f64::MIN, f64::max);
    if max > s.cap_hours_week {
        return None;
    }
    let change = (
        pct(total, s.baseline_hours),
        pct(week_hours.len() as f64, s.baseline_weeks),
    );
    let mut fields = vec![
        ("started", J::Str(civil(since))),
        ("weeks", J::List(weeks)),
        ("total_hours", J::Float(total)),
        ("max_week_hours", J::Float(max)),
        ("cap_hours_week", J::Float(s.cap_hours_week)),
        (
            "baseline",
            J::map(vec![
                ("hours", J::Float(s.baseline_hours)),
                ("weeks", J::Float(s.baseline_weeks)),
            ]),
        ),
        (
            "change_pct",
            J::map(vec![
                ("hours", J::Float(change.0)),
                ("weeks", J::Float(change.1)),
            ]),
        ),
    ];
    let value = J::map(fields.clone());
    if preview {
        fields.push(("preview", J::Bool(true)));
    }
    let (text, page) = if args.flag("json") {
        (dumps(&J::map(fields), Some(1))? + "\n", None)
    } else {
        let steps = planned
            .iter()
            .map(|w| {
                Some(format!(
                    "week {:>2} {}  {:<26} {:>4} h  {}",
                    w.n,
                    w.from,
                    w.phase,
                    fmt_g(w.hours)?,
                    w.outcome
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let run = plan_page(&planned, since, total, max, change, preview)?;
        let head = if preview {
            super::say_text("preview: the search has no start yet, so nothing was saved; save it with careerbrew jobs plan --start YYYY-MM-DD", terms)
        } else {
            String::new()
        };
        (head, Some((run_page::open(ctx)?, run, steps)))
    };
    let end = |text: String| match page {
        Some((pages, run, steps)) => finish_page(ctx, pages, &run, text, &steps, terms),
        None => ok(text, 0),
    };
    if preview {
        return end(text);
    }
    if let Some(st) = &start {
        write_start(ctx, io, st)?;
    }
    io.store()
        .write_json(&io.jobs("search-plan.json")?, &value.canon())
        .ok()?;
    emit(
        ctx,
        "search.plan",
        vec![
            ("action", J::str("set")),
            ("weeks", J::Int(week_hours.len() as i64)),
            ("hours", J::Float(total)),
        ],
    )?;
    end(text)
}
