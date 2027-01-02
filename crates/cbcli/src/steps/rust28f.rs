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
//! - an unreadable team settings layer, or for a run page a zone the page clock could
//!   read differently.
//! - a number with digit separators or non-ASCII digits, an ISO week date,
//!   and any stored value Python would read or print in a way this module
//!   does not copy byte for byte (a float outside the plain `repr` range).
//!
//! Every refusal comes before any write.
//!
//! The measure itself (`search.compute`) is in `careerbrew_career::search`,
//! so the web server can use it too (#1356).
use super::rust18::{ok, py_now_utc, read_map_yaml};
use super::rust25::BrokenBaseline;
use crate::handover::blame;
use careerbrew_vault::atomic::StoreError;
use std::io::ErrorKind;
type Preferences = serde_json::Map<String, serde_json::Value>;
use super::{run_page, Ctx};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_career::search::{
    civil, compute, dumps, float_repr, fmt_g, funnel, funnel_counts, funnel_json, inputs, log_rows,
    observed_value, pct, py_day, settings, started, sum_round, switch_weeks, today,
    tracked_applications, Io, Parsed2, Settings, SwitchWeek, CAP_HOURS_WEEK, J,
};
pub(super) use careerbrew_career::stored::py_round;
use careerbrew_career::when;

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
    if super::rust19::corporate(ctx)? {
        return super::rust19::role_error(ctx, name);
    }
    if name == "jobs.plan" {
        // Team workflow defaults cannot set the search or practice keys.
        // Still validate the selected layer before writing a plan.
        ctx.team_layers()?;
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
        // Reads only the preferences and the bet, not the search files.
        "jobs.metric" if args.text("name") == Some("income-per-hour") => {
            income_metric(args, ctx, &io, &terms)
        }
        "jobs.metric" | "jobs.week" if inputs(&io, &public_dir()?).is_none() => practice_stop(),
        "jobs.metric" => metric(args, &io, &terms),
        "jobs.week" => week(args, ctx, &io, &terms),
        "jobs.plan" => plan(args, ctx, &io, &terms),
        _ => None,
    }
}

// ---------- values: JSON and Python number spellings ----------

/// `f"{x:+.1f}"`.
fn fmt_signed(x: f64) -> String {
    format!("{x:+.1}")
}

// ---------- dates (days since 1970-01-01) ----------

// ---------- settings and stored rows ----------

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

/// A CLI value, or the `SearchError` text Python prints for it. The outer
/// None keeps a spelling only Python reads.
type Read<T> = Option<Result<T, String>>;

/// `search._number` for an ASCII spelling without digit separators.
fn number(text: Option<&str>, name: &str, low: f64, high: f64) -> Read<Option<f64>> {
    let Some(text) = text else {
        return Some(Ok(None));
    };
    if !text.is_ascii() || text.contains('_') {
        return blame("plain digits and at most one");
    }
    let Ok(n) = text.trim().parse::<f64>() else {
        return Some(Err(format!("{name} must be a number")));
    };
    if !n.is_finite() || !(low..=high).contains(&n) {
        let (low, high) = (fmt_g(low)?, fmt_g(high)?);
        return Some(Err(format!("{name} must be between {low} and {high}")));
    }
    float_repr(n)?;
    Some(Ok(Some(n)))
}

/// A `--date` value, also in the compact `YYYYMMDD` form.
fn arg_day(text: Option<&str>, today: i64) -> Read<i64> {
    let Some(text) = text.filter(|text| !text.is_empty()) else {
        return Some(Ok(today));
    };
    let compact = (text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("{}-{}-{}", &text[..4], &text[4..6], &text[6..]));
    let Some(day) = py_day(compact.as_deref().unwrap_or(text)) else {
        return blame("date as YYYY-MM-DD");
    };
    Some(match day {
        Parsed2::Day(day) => Ok(day),
        Parsed2::Bad => Err(format!(
            "not a date: use YYYY-MM-DD (got {})",
            careerbrew_career::py::repr(text)
        )),
    })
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
) -> Read<Start> {
    let today = today(&ctx.root)?;
    let cur = settings(io)?;
    let day = day.filter(|day| !day.is_empty());
    let given = match arg_day(day, today)? {
        Ok(given) => given,
        Err(message) => return Some(Err(message)),
    };
    // A start in the future is refused (issue 399).
    if day.is_some() && given > today {
        return Some(Err("search start cannot be in the future".into()));
    }
    // Without `--date`, a start already set stays (issue 827).
    let started = match (day, cur.started) {
        (None, Some(set)) => set,
        _ => given,
    };
    macro_rules! value {
        ($text:expr, $name:expr, $low:expr, $high:expr) => {
            match number($text, $name, $low, $high)? {
                Ok(value) => value,
                Err(message) => return Some(Err(message)),
            }
        };
    }
    let pace = value!(hpw, "hours per week", 0.5, MAX_HOURS_PER_WEEK);
    let bh = value!(bh, "baseline hours", 1.0, 5000.0).unwrap_or(cur.baseline_hours);
    let bw = value!(bw, "baseline weeks", 1.0, 260.0).unwrap_or(cur.baseline_weeks);
    let cap = pace.map_or(cur.cap_hours_week, |hours| CAP_HOURS_WEEK.max(hours));
    let hpw = pace.unwrap_or(cur.hours_per_week);
    for value in [bh, bw, hpw, cap] {
        float_repr(value)?;
        fmt_g(value)?;
    }
    Some(Ok(Start {
        settings: Settings {
            started: Some(started),
            baseline_hours: bh,
            baseline_weeks: bw,
            cap_hours_week: cap,
            hours_per_week: hpw,
            baseline_funnel: cur.baseline_funnel,
        },
        started,
    }))
}

/// `--baseline-funnel`: `int(part)` for each part, then `_funnel_counts`.
/// The count type is what `funnel_counts` returns.
fn arg_funnel(text: &str) -> Read<[i64; 4]> {
    if text.contains('_') || !text.is_ascii() {
        return None;
    }
    let parts: Result<Vec<i64>, _> = text.split(',').map(|part| part.trim().parse()).collect();
    let Ok(parts) = parts else {
        return Some(Err(
            "baseline funnel needs four integer counts: applied,screen,onsite,offer".into(),
        ));
    };
    Some(funnel_counts(&parts).ok_or_else(|| {
        "baseline funnel needs four nonnegative counts in descending stage order: applied,screen,onsite,offer".into()
    }))
}

fn search_error(ctx: &Ctx, command: &str, message: &str) -> Option<Outcome> {
    Some(super::rust14::cli_error(
        ctx,
        command,
        "searcherror",
        message,
    ))
}

/// Writes the settings and emits `search.start`.
fn write_start(ctx: &Ctx, io: &Io, s: &Start) -> Option<()> {
    let st = &s.settings;
    let mut value = J::map(vec![
        ("started", J::Str(civil(s.started))),
        ("baseline_hours", J::Float(st.baseline_hours)),
        ("baseline_weeks", J::Float(st.baseline_weeks)),
        ("cap_hours_week", J::Float(st.cap_hours_week)),
        ("hours_per_week", J::Float(st.hours_per_week)),
    ]);
    if let (J::Map(fields), Some(counts)) = (&mut value, st.baseline_funnel) {
        fields.push(("baseline_funnel".into(), funnel_json(counts)));
    }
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
    let kept = args.text("date").is_none() && settings(io)?.started.is_some();
    let mut s = match start_values(
        ctx,
        io,
        args.text("date"),
        args.text("baseline_hours"),
        args.text("baseline_weeks"),
        args.text("hours_per_week"),
    )? {
        Ok(start) => start,
        Err(message) => return search_error(ctx, "jobs.search-start", &message),
    };
    if let Some(text) = args.text("baseline_funnel") {
        match arg_funnel(text)? {
            Ok(counts) => s.settings.baseline_funnel = Some(counts),
            Err(message) => return search_error(ctx, "jobs.search-start", &message),
        }
    }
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
    let h = match number(Some(args.text("hours")?), "hours", 0.05, 16.0)? {
        Ok(h) => py_round(h?, 2),
        Err(message) => return search_error(ctx, "jobs.hours", &message),
    };
    let day = match arg_day(args.text("date"), today(&ctx.root)?)? {
        Ok(day) => day,
        Err(message) => return search_error(ctx, "jobs.hours", &message),
    };
    // Issue 767: the row is kept, but no total counts a day before the start.
    let started = settings(io)?.started.filter(|started| day < *started);
    let day = civil(day);
    let at = when::iso_seconds(&py_now_utc(ctx)?);
    let mut line = format!("logged {} h {kind} on {day}\n", fmt_g(h)?);
    if let Some(started) = started {
        line.push_str(&format!(
            "note: {day} is before the search start {}, so no total counts it; to count it: careerbrew jobs search-start --date {day}\n",
            civil(started)
        ));
    }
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

/// `public.cards_dir()`: `CAREERBREW_PUBLIC_CARDS` when set and not empty.
fn public_dir() -> Option<std::path::PathBuf> {
    match std::env::var("CAREERBREW_PUBLIC_CARDS") {
        Ok(dir) if !dir.is_empty() => Some(dir.into()),
        Ok(_) | Err(std::env::VarError::NotPresent) => {
            Some(super::rust21::repo()?.join("knowledge/cards"))
        }
        Err(_) => None,
    }
}

/// A damaged practice or job-switch file: refused before a write.
fn practice_stop() -> Option<Outcome> {
    Some(Outcome {
        stdout: String::new(),
        stderr: "error: a saved practice or job-switch file cannot be read; check a file with `careerbrew data show <file> --keys`, then fix it with `careerbrew data edit <file>`\n".into(),
        code: 2,
        emit_event: false,
    })
}

/// `config.JOB_DRILL_AREAS`, with the plan block and command for each.
const AREAS: &[(&str, &str, &str)] = &[
    (
        "coding",
        "coding drill: practice your weakest area",
        "careerbrew exercises list",
    ),
    (
        "system-design",
        "system-design drill: practice your weakest area",
        "careerbrew ops mode interview/practice",
    ),
    (
        "behavioral",
        "behavioral drill: practice your weakest area",
        "careerbrew ops mode interview/practice",
    ),
];

const STAGE_PAIRS: [(&str, &str); 3] = [
    (
        "applied-to-screen",
        "applied-to-screen: rehearse a targeted application pitch",
    ),
    (
        "screen-to-onsite",
        "screen-to-onsite: rehearse a recruiter call",
    ),
    (
        "onsite-to-offer",
        "onsite-to-offer: rehearse an onsite interview",
    ),
];

fn setting_stop(key: &str, what: &str) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("error: {key} {what}; set it again with careerbrew config set {key}\n"),
        code: 2,
        emit_event: false,
    }
}

/// `_saved_funnel`: the `jobs_last_funnel` setting, `None` when it is empty.
fn last_funnel(preferences: &Preferences) -> Result<Option<[i64; 4]>, Outcome> {
    let Some(value) = preferences.get("jobs_last_funnel") else {
        return Ok(None);
    };
    let stop = || setting_stop("jobs_last_funnel", "needs four non-increasing stage counts");
    let items = value.as_array().ok_or_else(stop)?;
    if items.is_empty() {
        return Ok(None);
    }
    items
        .iter()
        .map(|n| n.as_i64().filter(|n| *n <= 999_999_999))
        .collect::<Option<Vec<_>>>()
        .and_then(|counts| funnel_counts(&counts))
        .map(Some)
        .ok_or_else(stop)
}

/// `stage_rates`: the pass rate of each step, none when nothing reached it.
fn stage_rates(counts: [i64; 4]) -> [Option<f64>; 3] {
    [0, 1, 2].map(|i| (counts[i] != 0).then(|| counts[i + 1] as f64 / counts[i] as f64))
}

/// `_lowest_stage`: the first step with the lowest rate under 1.
fn lowest_stage(counts: [i64; 4]) -> Option<usize> {
    let mut lowest: Option<(usize, f64)> = None;
    for (stage, rate) in stage_rates(counts).into_iter().enumerate() {
        if let Some(rate) = rate.filter(|r| *r < 1.0) {
            if lowest.is_none_or(|(_, low)| rate < low) {
                lowest = Some((stage, rate));
            }
        }
    }
    lowest.map(|(stage, _)| stage)
}

/// Both commands prefer the saved search. A malformed older setting
/// must not prevent use of a valid search baseline.
struct Baseline {
    counts: Option<[i64; 4]>,
    invalid_legacy: bool,
}

impl Baseline {
    fn read(search: &Settings, preferences: &Preferences) -> Result<Self, Outcome> {
        let legacy = last_funnel(preferences);
        if let Some(counts) = search.baseline_funnel {
            return Ok(Self {
                counts: Some(counts),
                invalid_legacy: legacy.is_err(),
            });
        }
        Ok(Self {
            counts: legacy?,
            invalid_legacy: false,
        })
    }

    fn finish(&self, mut output: Outcome, terms: &[String]) -> Option<Outcome> {
        if self.invalid_legacy {
            output.stderr.push_str(&super::say_text(
                "Warning: jobs_last_funnel is invalid. Using the search-start baseline.",
                terms,
            ));
        }
        Some(output)
    }
}

/// `_practice_blocks`.
fn practice_blocks(preferences: &Preferences, baseline: [i64; 4]) -> Result<Vec<Block>, Outcome> {
    let mut blocks = Vec::new();
    if let Some(value) = preferences.get("jobs_weakest_first") {
        let stop = || setting_stop("jobs_weakest_first", "needs distinct drill areas");
        let mut seen = Vec::new();
        for item in value.as_array().ok_or_else(stop)? {
            let area = item
                .as_str()
                .and_then(|name| AREAS.iter().find(|a| a.0 == name))
                .ok_or_else(stop)?;
            if seen.contains(area) {
                return Err(stop());
            }
            seen.push(*area);
        }
        if let Some(area) = seen.first() {
            blocks.push((0.75, area.1, area.2));
        }
    }
    if let Some(stage) = lowest_stage(baseline) {
        blocks.push((
            0.25,
            STAGE_PAIRS[stage].1,
            "careerbrew ops mode interview/practice",
        ));
    }
    Ok(blocks)
}

/// The card step that is left after the practice blocks take their hours.
fn cards_step(practice: &[Block]) -> Block {
    let left = DAILY[0].0 - practice.iter().map(|b| b.0).sum::<f64>();
    let what = if left == 0.25 {
        "cards: 15 min of spaced retrieval across the week (mixed topics)"
    } else if left == 0.5 {
        "cards: 30 min of spaced retrieval across the week (mixed topics)"
    } else {
        "cards: 60 min of spaced retrieval across the week (mixed topics)"
    };
    (left, what, DAILY[0].2)
}

/// `jobs metric funnel`: the pass rates of the last search and this one.
fn funnel_metric(args: &Parsed, io: &Io, terms: &[String]) -> Option<Outcome> {
    let preferences = read_map_yaml(&std::path::Path::join(&io.root, "settings.yaml"))?;
    let search = settings(io)?;
    let source = match Baseline::read(&search, &preferences) {
        Ok(source) => source,
        Err(stop) => return Some(stop),
    };
    let today = today(&io.root)?;
    let since = started(&search, &log_rows(io)?, today);
    let apps = tracked_applications(io)?;
    let baseline = source
        .counts
        .unwrap_or_else(|| funnel(&apps, None, Some(since)));
    let current = funnel(&apps, Some(since), None);
    let stage = lowest_stage(baseline);
    if args.flag("json") {
        let rates = |counts| {
            let [screen, onsite, offer] = stage_rates(counts).map(|r| r.map_or(J::Null, J::Float));
            J::map(vec![
                (STAGE_PAIRS[0].0, screen),
                (STAGE_PAIRS[2].0, offer),
                (STAGE_PAIRS[1].0, onsite),
            ])
        };
        let counts = |c: [i64; 4]| {
            J::map(vec![
                ("applied", J::Int(c[0])),
                ("offer", J::Int(c[3])),
                ("onsite", J::Int(c[2])),
                ("screen", J::Int(c[1])),
            ])
        };
        let mut fields = vec![
            ("baseline", counts(baseline)),
            ("baseline_rates", rates(baseline)),
            ("current", counts(current)),
            ("current_rates", rates(current)),
            (
                "focus_stage",
                stage.map_or(J::Null, |s| J::str(STAGE_PAIRS[s].0)),
            ),
        ];
        if search.baseline_funnel.is_some() {
            fields.push(("baseline_source", J::str("search-start")));
        }
        return source.finish(ok(dumps(&J::map(fields), None)? + "\n", 0)?, terms);
    }
    let prefix = if search.baseline_funnel.is_some() {
        "Baseline from search-start. "
    } else {
        ""
    };
    let measured = stage.and_then(|s| Some((s, stage_rates(current)[s]?)));
    let Some((stage, rate)) = measured else {
        let text = format!("{prefix}no measured pass rate for the previous funnel's weakest stage");
        return source.finish(ok(super::say_text(&text, terms), 1)?, terms);
    };
    let label = super::say_text(
        &format!("{prefix}{}: current pass rate", STAGE_PAIRS[stage].0),
        terms,
    );
    source.finish(ok(format!("{label}\n{}\n", fmt_g(rate)?), 0)?, terms)
}

/// `jobs metric income-per-hour`: yearly pay over yearly hours worked.
fn income_metric(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    const NAME: &str = "income-per-hour";
    args.accept(&["json"]);
    let Some(read) = careerbrew_career::center::income_per_hour(io) else {
        return unread_preferences(ctx, io);
    };
    let value = match read {
        Ok(value) => value,
        Err(why) => return ctx.python_error("jobs.metric", "searcherror", &why),
    };
    let bet = super::rust25::income_bet(ctx)?;
    match bet.as_ref().and_then(|bet| bet.broken) {
        Some(BrokenBaseline::NonFinite(index)) => {
            let file = "indie/measures.jsonl";
            let (bytes, sealed) = io.store().read_record(&ctx.root.join(file), false).ok()??;
            let line = if sealed {
                None
            } else {
                careerbrew_vault::damaged::line_of(
                    std::str::from_utf8(&bytes).ok()?,
                    "jsonl",
                    &[&index.to_string(), "value"],
                )
            };
            let place = line.map_or_else(
                || format!("item {}, key value", index + 1),
                |n| format!("line {n}"),
            );
            return Some(super::rust28c::damaged_stop(
                careerbrew_vault::damaged::message(
                    file,
                    &place,
                    "value must be finite",
                    "restore it from a backup",
                ),
            ));
        }
        Some(BrokenBaseline::NoValue) => return ctx.python_key_error("jobs.metric", "value"),
        Some(BrokenBaseline::NotANumber) => {
            let why = "income-per-hour: the baseline reading of the careerbrew bet has a value that is not a number (careerbrew data edit indie/measures.jsonl)";
            return crashed(ctx, "typeerror", why);
        }
        None => {}
    }
    let (success, pivot, baseline) = match bet {
        Some(bet) => (bet.success, bet.pivot, bet.baseline),
        None => (J::Null, J::Null, None),
    };
    // Python counts `True` as 1.
    let base = baseline.as_ref().map_or(0.0, |(base, _)| match base {
        J::Bool(true) => 1.0,
        other => other.num(),
    });
    let change = if base == 0.0 {
        J::Null
    } else {
        J::Float(py_round((value - base) / base * 100.0, 1))
    };
    if args.flag("json") {
        let (base, started) = match baseline {
            Some((base, day)) => (base, J::Str(day)),
            None => (J::Null, J::Null),
        };
        let out = J::map(vec![
            ("metric", J::str(NAME)),
            ("value", J::Float(value)),
            ("unit", J::str("CAD per hour")),
            ("baseline", base),
            ("change_pct", change),
            ("started", started),
            ("target", success),
            ("pivot", pivot),
        ]);
        return ok(dumps(&out, None)? + "\n", 0);
    }
    let what = "yearly pay divided by yearly hours worked (hours a week x working weeks); higher is better";
    let suffix = match change {
        J::Float(c) => format!("; {}% against the baseline", fmt_signed(c)),
        _ => String::new(),
    };
    let label = super::say_text(&format!("{NAME}: {what}{suffix}"), terms);
    ok(format!("{label}{value:.2}\n"), 0)
}

/// Python ends in a traceback here: one line says why, with exit 1.
fn crashed(ctx: &Ctx, class: &str, why: &str) -> Option<Outcome> {
    let mut outcome = ctx.python_error("jobs.metric", class, why)?;
    outcome.code = 1;
    Some(outcome)
}

/// Report unreadable preferences without creating a key during diagnosis.
fn unread_preferences(ctx: &Ctx, io: &Io) -> Option<Outcome> {
    let path = io.jobs("preferences-2027.yaml")?;
    let damage = |place: &str| {
        Some(super::rust28c::damaged_stop(
            careerbrew_vault::damaged::message(
                "jobs/preferences-2027.yaml",
                place,
                "unreadable preferences",
                "restore it from a backup",
            ),
        ))
    };
    match io.store().read_bytes(&path, false) {
        Err(StoreError::NoKey | StoreError::Vault) => damage("item 1, key preferences"),
        Ok(Some(bytes)) => {
            let Some(why) = super::rust28a::decode_error(&bytes) else {
                let text = std::str::from_utf8(&bytes).ok()?;
                let line = text
                    .lines()
                    .position(|line| line.contains(['!', '\t']))
                    .unwrap_or_default()
                    + 1;
                return damage(&format!("line {line}"));
            };
            ctx.python_error("jobs.metric", "unicodedecodeerror", &why)
        }
        Err(StoreError::Io(error)) if error.kind() == ErrorKind::IsADirectory => crashed(
            ctx,
            "isadirectoryerror",
            "income-per-hour: jobs/preferences-2027.yaml is a folder, not a file",
        ),
        Err(StoreError::Io(error)) if error.kind() == ErrorKind::PermissionDenied => {
            let why = super::rust25::python_os_error(&error, &path);
            ctx.python_error("jobs.metric", "permissionerror", &why)
        }
        _ => None,
    }
}

fn metric(args: &Parsed, io: &Io, terms: &[String]) -> Option<Outcome> {
    let name = args.text("name")?;
    if name == "funnel" {
        return funnel_metric(args, io, terms);
    }
    let &(_, unit, what) = METRICS.iter().find(|m| m.0 == name)?;
    let data = compute(io, &public_dir()?)?;
    let comparison = data.get("comparisons")?.get(name)?;
    let value = observed_value(&data, name).map(J::num);
    let change = data
        .get("change_pct")?
        .get(name)
        .cloned()
        .unwrap_or(J::Null);
    if args.flag("json") {
        let out = J::map(vec![
            ("metric", J::str(name)),
            ("value", value.map_or(J::Null, J::Float)),
            (
                "unit",
                comparison
                    .get("unit")
                    .cloned()
                    .unwrap_or_else(|| J::str(unit)),
            ),
            ("comparison", comparison.clone()),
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
    let shown = match value {
        None => "no data yet".to_owned(),
        Some(number) => fmt_g(number)?,
    };
    ok(format!("{label}{shown}\n"), 0)
}

/// Ends a command with its run page (`report.finish`); `steps` are the
/// lines printed when `run_pages` is off (`cli.run_say`).
pub(super) fn finish_page(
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
    let mut value = match observed_value(data, name) {
        Some(value) => fmt_g(value.num())?,
        None => "no observations".to_owned(),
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
    let percent = |name: &str| match observed_value(data, name) {
        Some(rate) => format!("{:.0}%", rate.num() * 100.0),
        None if matches!(name, "drill-score" | "card-retention") => "no data yet".to_owned(),
        None => "–".to_owned(),
    };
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
    // The label names a target that the saved job-switch plan set.
    let source = match at(data, &["baseline", "target_source"]) {
        Some(J::Str(from)) if from == "plan" => " from the saved plan",
        _ => "",
    };
    let cost = at(data, &["comparisons", "hours-per-offer"])?;
    let count = data.get("offers")?.num();
    let hours = |key: &str| fmt_g(cost.get(key)?.num());
    let (label, evidence) = if count == 0.0 {
        (
            format!("Hours so far: {} (baseline {} for the whole search, target {}{source}, pivot over {})",
                shown("hours-total")?, hours("baseline")?, hours("target")?, hours("pivot")?),
            format!("hours logged {} ({hours_vs}); {offers} offer(s)", shown("hours-total")?),
        )
    } else {
        let basis = if cost.get("unit").is_some() {
            ""
        } else {
            " for the whole earlier search"
        };
        (
            format!(
                "Hours per offer: {} (baseline {}{basis}, target {}{source}, pivot over {})",
                shown("hours-per-offer")?,
                hours("baseline")?,
                hours("target")?,
                hours("pivot")?
            ),
            format!(
                "hours per offer {} ({hours_vs}); {offers} offer(s)",
                shown("hours-per-offer")?
            ),
        )
    };
    let mut done = vec![
        item(label, "hours", evidence),
        item(
            format!(
                "Weeks so far: {} (baseline {}, target {}{source}, pivot over {})",
                shown("weeks-to-offer")?,
                base("weeks")?,
                base("target_weeks")?,
                base("pivot_weeks")?
            ),
            "weeks",
            weeks_vs.clone(),
        ),
    ];
    let per_week =
        at(data, &["baseline", "hours"])?.num() / at(data, &["baseline", "weeks"])?.num();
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
            percent("applied-to-screen"),
            percent("screen-to-onsite"),
            percent("onsite-to-offer")
        ),
    ));
    done.push(run_page::Item {
        label: format!(
            "Practice: drill score {} (14 days), card retention {} (30 days)",
            percent("drill-score"),
            percent("card-retention")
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
    let count =
        |name: &'static str, shown: String, json: String| run_page::Count { name, shown, json };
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
        tables: vec![run_page::Table::new(
            "Weekly activity",
            &[
                "Week",
                "From",
                "Logged hours",
                "Applied",
                "Screens",
                "Onsites",
                "Offers",
            ],
            rows,
        )],
        page_headline: headline.clone(),
        headline,
    })
}

fn week(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    let data = compute(io, &public_dir()?)?;
    let (text, page) = if args.flag("json") {
        (dumps(&data, Some(1))? + "\n", None)
    } else {
        let J::Map(values) = data.get("values")? else {
            return None;
        };
        let has_offer = data.get("offers")?.num() > 0.0;
        let steps = values
            .iter()
            .filter(|(name, _)| has_offer || name != "hours-per-offer")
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
    steps: Vec<Block>,
}

/// A number of hours as Python holds it: a whole number stays whole.
#[derive(Clone, Copy)]
struct Hours {
    value: f64,
    whole: bool,
}

impl Hours {
    fn of(n: &serde_json::Number) -> Option<Self> {
        Some(Self {
            value: n.as_f64()?,
            whole: !n.is_f64(),
        })
    }

    fn json(self) -> J {
        if self.whole {
            J::Int(self.value as i64)
        } else {
            J::Float(self.value)
        }
    }

    fn repr(self) -> Option<String> {
        if self.whole {
            Some((self.value as i64).to_string())
        } else {
            float_repr(self.value)
        }
    }
}

/// `STRATEGY_STAGES`: the only stage words that reach the output.
const STRATEGY_STAGES: [&str; 9] = [
    "study",
    "foundations",
    "prep",
    "warm-up",
    "applications",
    "top pick",
    "stretch",
    "interview loops",
    "negotiation",
];

/// A week of the starter plan or of the saved strategy.
struct Planned {
    week: Week,
    hours: Hours,
}

/// The fifteen-week starter plan, with the practice blocks first.
fn starter_weeks(since: i64, practice: &[Block]) -> Vec<Planned> {
    let mut planned = Vec::new();
    for (lo_week, hi_week, phase, outcome, steps) in PHASES {
        for n in *lo_week..=*hi_week {
            let blocks: Vec<Block> = if practice.is_empty() {
                steps.iter().chain(DAILY).copied().collect()
            } else {
                practice
                    .iter()
                    .chain(*steps)
                    .chain(std::iter::once(&cards_step(practice)))
                    .chain(&DAILY[1..])
                    .copied()
                    .collect()
            };
            let hours = py_round(blocks.iter().fold(0.0, |a, b| a + b.0), 2);
            let lo = since + 7 * (n - 1);
            planned.push(Planned {
                week: Week {
                    n,
                    from: civil(lo),
                    to: civil(lo + 6),
                    phase,
                    outcome,
                    hours,
                    steps: blocks,
                },
                hours: Hours {
                    value: hours,
                    whole: false,
                },
            });
        }
    }
    planned
}

/// The weeks of the saved job-switch plan: its hours, no steps.
fn strategy_weeks(rows: &[SwitchWeek]) -> Option<Vec<Planned>> {
    rows.iter()
        .map(|row| {
            let hours = Hours::of(&row.hours)?;
            let stage = row.stage.to_lowercase();
            Some(Planned {
                week: Week {
                    n: row.week,
                    from: civil(row.day),
                    to: civil(row.day + 6),
                    phase: STRATEGY_STAGES
                        .into_iter()
                        .find(|known| *known == stage)
                        .unwrap_or("saved strategy"),
                    outcome: "See the weekly task and checkpoint in Command center.",
                    hours: hours.value,
                    steps: Vec::new(),
                },
                hours,
            })
        })
        .collect()
}

/// `cli.main` on a `SearchError` from `jobs plan`.
fn plan_stop(ctx: &Ctx, terms: &[String], message: &str) -> Outcome {
    let message = super::say_text(message, terms);
    let message = message.strip_suffix('\n').unwrap_or(&message);
    super::rust14::cli_error(ctx, "jobs.plan", "searcherror", message)
}

/// `runs.search_plan` (`started` is the week-1 day; a preview saves nothing).
fn plan_page(
    weeks: &[Week],
    started: i64,
    total: Hours,
    max: Hours,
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
    if next.is_empty() {
        next.push(run_page::Item {
            label: "Open Job search → Command center for the weekly tasks and checkpoints".into(),
            id: "strategy".into(),
            command: "careerbrew open".into(),
            ..Default::default()
        });
    }
    next.truncate(12);
    let (hours_pct, weeks_pct) = change;
    let day = civil(started);
    let tail = format!(
        ": {} weeks ({}%), {} h ({}%) against the baseline; at most {} h a week",
        weeks.len(),
        fmt_signed(weeks_pct),
        fmt_g(total.value)?,
        fmt_signed(hours_pct),
        fmt_g(max.value)?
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
    let count =
        |name: &'static str, shown: String, json: String| run_page::Count { name, shown, json };
    Some(run_page::Run {
        run: "job-search-plan",
        title: "Job search plan",
        done: Vec::new(),
        blockers: Vec::new(),
        next,
        counts: vec![
            count("weeks", weeks.len().to_string(), weeks.len().to_string()),
            count("hours", fmt_g(total.value)?, total.repr()?),
            count("max_week_hours", fmt_g(max.value)?, max.repr()?),
        ],
        commands: &["careerbrew jobs plan", "careerbrew jobs week"],
        tables: vec![run_page::Table::new(
            "Planned weeks",
            &["Week", "Dates", "Phase", "Planned hours", "Goal", "Steps"],
            rows,
        )],
        headline,
        page_headline,
    })
}

fn plan(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    let preferences = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let cur = settings(io)?;
    let source = match Baseline::read(&cur, &preferences) {
        Ok(source) => source,
        Err(stop) => return Some(stop),
    };
    let today = today(&ctx.root)?;
    let given = args.text("start");
    let (planned, since, saved) = match switch_weeks(io)? {
        Some(rows) => {
            let Some(rows) = rows else {
                return Some(plan_stop(
                    ctx,
                    terms,
                    "open the strategy page in Command center and update its dated weeks and hours",
                ));
            };
            let since = rows.first()?.day;
            if let Some(day) = given.filter(|day| !day.is_empty()) {
                match arg_day(Some(day), today)? {
                    Ok(day) if day == since => {}
                    Ok(_) => {
                        return Some(plan_stop(ctx, terms, "the start date differs from the saved strategy; update the strategy or omit --start"));
                    }
                    Err(message) => return Some(plan_stop(ctx, terms, &message)),
                }
            }
            (strategy_weeks(&rows)?, since, true)
        }
        None => {
            if io.jobs("preferences-2027.yaml")?.try_exists().ok()? {
                return Some(plan_stop(ctx, terms, "jobs/preferences-2027.yaml disables the starter plan even when empty. No strategy with dated weeks was found. Ask your agent to use careerbrew-switch-strategy to save dated weeks with hours, then rerun careerbrew jobs plan."));
            }
            let since = match (given, cur.started) {
                (Some(day), _) if !day.is_empty() => match arg_day(Some(day), today)? {
                    Ok(day) => day,
                    Err(message) => return Some(plan_stop(ctx, terms, &message)),
                },
                (_, Some(day)) => day,
                (_, None) => today,
            };
            let counts = match source.counts {
                Some(counts) => counts,
                None => {
                    let cutoff = if given.is_some() || cur.started.is_some() {
                        since
                    } else {
                        started(&cur, &log_rows(io)?, today)
                    };
                    funnel(&tracked_applications(io)?, None, Some(cutoff))
                }
            };
            let practice = match practice_blocks(&preferences, counts) {
                Ok(practice) => practice,
                Err(stop) => return Some(stop),
            };
            (starter_weeks(since, &practice), since, false)
        }
    };
    let total = if planned.iter().all(|p| p.hours.whole) {
        Hours {
            value: planned.iter().map(|p| p.hours.value).sum(),
            whole: true,
        }
    } else {
        Hours {
            value: sum_round(planned.iter().map(|p| p.hours.value), 1).num(),
            whole: false,
        }
    };
    // `max` keeps the first of equal weeks, and with it int or float.
    let max = planned
        .iter()
        .map(|p| p.hours)
        .reduce(|a, b| if b.value > a.value { b } else { a })?;
    if max.value > cur.cap_hours_week {
        let message = format!(
            "a plan week needs {} h, over the {} h cap",
            max.repr()?,
            fmt_g(cur.cap_hours_week)?
        );
        return Some(plan_stop(ctx, terms, &message));
    }
    // `start()` runs with `--start`, and for a saved strategy with no start
    // yet. A starter plan with no start is a preview that saves nothing
    // (issue 764) and begins today.
    let preview = !saved && given.is_none() && cur.started.is_none();
    let start = if given.is_some() || (saved && cur.started.is_none()) {
        if since > today {
            return Some(plan_stop(
                ctx,
                terms,
                "search start cannot be in the future",
            ));
        }
        Some(start_values(ctx, io, Some(&civil(since)), None, None, None)?.ok()?)
    } else {
        None
    };
    let s = start.as_ref().map_or(&cur, |st| &st.settings);
    let week_count = planned.len();
    let weeks: Vec<J> = planned
        .iter()
        .map(|p| {
            let w = &p.week;
            J::map(vec![
                ("week", J::Int(w.n)),
                ("from", J::Str(w.from.clone())),
                ("to", J::Str(w.to.clone())),
                ("phase", J::str(w.phase)),
                ("outcome", J::str(w.outcome)),
                ("hours", p.hours.json()),
                (
                    "steps",
                    J::List(
                        w.steps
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
            ])
        })
        .collect();
    let planned: Vec<Week> = planned.into_iter().map(|p| p.week).collect();
    let change = (
        pct(total.value, s.baseline_hours),
        pct(week_count as f64, s.baseline_weeks),
    );
    let mut fields = vec![
        ("started", J::Str(civil(since))),
        ("weeks", J::List(weeks)),
        ("total_hours", total.json()),
        ("max_week_hours", max.json()),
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
        (head, Some((run_page::open_for_any_team(ctx)?, run, steps)))
    };
    let end = |text: String| {
        let output = match page {
            Some((pages, run, steps)) => finish_page(ctx, pages, &run, text, &steps, terms),
            None => ok(text, 0),
        }?;
        source.finish(output, terms)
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
            ("weeks", J::Int(week_count as i64)),
            ("hours", total.json()),
        ],
    )?;
    end(text)
}
