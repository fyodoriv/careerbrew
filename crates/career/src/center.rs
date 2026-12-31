//! The job search command center of US-117 (`jobs/center.py`).
//! None leaves inputs that Rust cannot yet match to the Python handler.

use crate::career_ops::{
    application_text, company_key, plain_spaces, report_files, report_files_listed, report_text,
    tracker_stages, ReportFile,
};
use crate::clock::{py_now, zone_name};
use crate::py::repr;
use crate::search::{self, civil, day_number, falsy, fmt_g, get, py_day, Io, Parsed2, J};
use crate::stored::py_round;
use crate::strategy;
use crate::when;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::pyyaml_read::NoValue;
use careerbrew_vault::transfer::Context;
use std::path::Path;
use std::time::SystemTime;

#[path = "center_news.rs"]
mod news;

#[path = "center_switch.rs"]
mod switch;

type Pairs = [(Canon, Canon)];
type ApplicationRows = [Vec<(Canon, Canon)>];

/// `TARGET_DEFAULTS`: key, default, low, high.
const TARGETS: [(&str, i64, i64, i64); 5] = [
    ("notice_weeks", 2, 0, 26),
    ("max_gap_weeks", 0, 0, 52),
    ("negotiate_weeks", 1, 0, 8),
    ("loop_weeks", 3, 1, 12),
    ("response_weeks", 2, 0, 12),
];
const LIVE_STAGES: [&str; 4] = ["applied", "screen", "onsite", "offer"];
const TIERS: [&str; 3] = ["dream", "target", "practice"];
const PREFERENCES: &str = "jobs/preferences-2027.yaml";

/// `center.build()`.
pub fn build(
    ctx: &Context,
    knowledge: Option<&Path>,
    public_cards: &Path,
    terms: &[String],
    check_measurement: impl Fn(&str) -> Option<Option<&'static str>>,
) -> Option<J> {
    let source = Io {
        ctx,
        root: ctx.root.clone(),
    };
    let root = source.root.as_path();
    // `center._today` keeps the pinned offset; `compute` reads it as `at`.
    let now = py_now(root)?;
    let today = day_number(&when::iso_seconds(&now)[..10])?;
    if search::today(root)? != today {
        return None;
    }
    let (report_dir, report_stamp) = report_times(root)?;
    let (files, unread) = report_files_listed(root)?;
    let chosen = source.read_json(&source.jobs("chosen.json")?)?;
    let picks = or_map(Some(&chosen))?;
    let apps = applications(&source, &files, &picks)?;
    let metrics = search::application_metrics(root, &apps)?;
    let switch = switch::read(&source, today, terms, check_measurement)?;
    let mut extras = search::practice(&source, public_cards)?;
    extras.plan = switch.as_ref().and_then(|plan| plan.target(today));
    let data = search::compute_with_applications(&source, metrics, &extras)?;
    let latest = latest_stages(&apps)?;
    let plan = current_strategy(
        &source,
        knowledge,
        &files,
        report_dir,
        report_stamp,
        Some((&picks, &apps)),
    )?;
    let (companies, chosen) = companies(&plan, &latest)?;
    let picked = picks.len() as i64;
    let target = target(&source, today, switch.as_ref())?;
    let openings = openings(root, today, report_stamp, (files, unread), &picks, &apps)?;
    let pipeline = pipeline(&source, &data, &latest, today)?;
    let hours = hours(&source, &data)?;
    let news = news::read(&source, today, terms)?;
    let next = next_actions(
        &source,
        today,
        &target,
        &pipeline,
        &hours,
        &openings,
        chosen,
        picked,
        news.as_ref(),
        switch.as_ref(),
    )?;
    let phase = match get(&plan, "phase") {
        Some(value) => json(value)?,
        None => J::Null,
    };
    Some(J::map(vec![
        ("today", J::Str(civil(today))),
        ("target", target.json),
        ("companies", J::List(companies)),
        ("companies_chosen", J::Bool(chosen)),
        ("picked", J::Int(picked)),
        ("phase", phase),
        ("openings", openings.json),
        ("news", news.map_or(J::Null, |news| news.json)),
        ("switch", switch.map_or(J::Null, |switch| switch.json)),
        ("pipeline", pipeline.json),
        ("hours", hours.json),
        ("next", J::List(next)),
    ]))
}

/// The report directory mtime detects removals. The newest entry dates openings.
fn report_times(root: &Path) -> Option<(Option<SystemTime>, Option<SystemTime>)> {
    let dir = root.join("career-ops/reports");
    if !dir.is_dir() {
        return Some((None, None));
    }
    let mut newest = None;
    for entry in std::fs::read_dir(&dir).ok()? {
        let entry = entry.ok()?;
        if entry.file_name().to_string_lossy().ends_with(".md") {
            newest = newest.max(Some(entry.metadata().ok()?.modified().ok()?));
        }
    }
    Some((Some(dir.metadata().ok()?.modified().ok()?), newest))
}

// ---------- stored values ----------

fn unique(pairs: &Pairs) -> bool {
    pairs.iter().enumerate().all(|(i, (k, _))| {
        matches!(k, Canon::Str(_)) && !pairs[..i].iter().any(|(have, _)| have == k)
    })
}

/// A value as `json.dumps(default=str)` writes it, in its stored key order.
fn json(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Int(n.to_string().parse().ok()?),
        Canon::Float(x) if x.is_finite() => J::Float(*x),
        Canon::Float(_) => J::Null,
        Canon::Str(s) => J::Str(s.clone()),
        Canon::List(items) => J::List(items.iter().map(json).collect::<Option<_>>()?),
        Canon::Map(pairs) if unique(pairs) => J::Map(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), json(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

/// `value or {}` as a map with text keys; None for another truthy value.
fn or_map(value: Option<&Canon>) -> Option<Vec<(Canon, Canon)>> {
    match value {
        Some(Canon::Map(pairs)) if unique(pairs) => Some(pairs.clone()),
        Some(other) if !falsy(other) => None,
        _ => Some(Vec::new()),
    }
}

fn list(value: Option<&Canon>) -> Option<&[Canon]> {
    match value {
        Some(Canon::List(items)) => Some(items),
        Some(other) if !falsy(other) => None,
        _ => Some(&[]),
    }
}

/// `str(value or "")` for text; None for another truthy value.
fn text(value: Option<&Canon>) -> Option<String> {
    match value {
        Some(Canon::Str(s)) => Some(s.clone()),
        Some(other) if !falsy(other) => None,
        _ => Some(String::new()),
    }
}

/// A company name on one line with whitespace that both parsers handle.
fn plain(text: &str) -> bool {
    application_text(text) && !text.contains('\n')
}

/// A goal date as text. A date without quotes in YAML is that date.
fn date_text(value: Option<&Canon>) -> Option<String> {
    match value {
        Some(Canon::Date(s) | Canon::DateTime(s)) => Some(s.chars().take(10).collect()),
        other => text(other),
    }
}

/// `_day(value)`: `date.fromisoformat(str(value)[:10])`, or no day.
fn day(value: Option<&Canon>) -> Option<Option<i64>> {
    let text = match value {
        None | Some(Canon::Null) => return Some(None),
        Some(Canon::Str(s)) if s.is_ascii() => &s[..s.len().min(10)],
        _ => return None,
    };
    Some(match py_day(text)? {
        Parsed2::Day(day) => Some(day),
        Parsed2::Bad => None,
    })
}

// ---------- target and timeline ----------

struct Milestone {
    id: &'static str,
    label: &'static str,
    day: i64,
    state: &'static str,
}

struct Target {
    started: bool,
    /// `goals.yaml` is not read, so the page must not ask to add to it.
    goals_marked: bool,
    /// `goals.yaml` cannot be read at all.
    goals_unread: bool,
    milestones: Vec<Milestone>,
    json: J,
}

/// A saved YAML file with a second byte-order mark is not read: the page
/// names it. None where the file cannot be read at all.
fn second_mark(source: &Io, path: &std::path::Path) -> Option<bool> {
    let text = source.store().read_text(path, None, true).ok()?;
    Some(text.is_some_and(|text| careerbrew_vault::json_yaml::stray_mark(&text)))
}

fn mark_problem(name: &str) -> String {
    format!("{name} holds a second byte-order mark, so it is not read: delete the mark")
}

/// `target_settings()`: the values in weeks, and the keys that were not valid.
fn target_settings(source: &Io) -> Option<([f64; 5], Vec<J>)> {
    let path = source.jobs("target.yaml")?;
    let mut problems = Vec::new();
    let raw = if second_mark(source, &path)? {
        problems.push(J::Str(mark_problem("jobs/target.yaml")));
        Canon::Null
    } else {
        source.store().read_yaml(&path, Canon::Null, true).ok()?
    };
    let raw = match raw {
        Canon::Map(pairs) if unique(&pairs) => pairs,
        Canon::Map(_) => return None,
        _ => Vec::new(),
    };
    let mut values = [0.0; 5];
    for (slot, (key, default, low, high)) in values.iter_mut().zip(TARGETS) {
        let number = match get(&raw, key) {
            None => Some(default as f64),
            // An integer too large for `f64` is out of every range.
            Some(Canon::Int(n)) => Some(search::int_f64(n).unwrap_or(f64::INFINITY)),
            Some(Canon::Float(x)) => Some(*x),
            Some(Canon::Str(text)) => py_float(text),
            Some(_) => None,
        };
        *slot = match number.filter(|n| (low as f64..=high as f64).contains(n)) {
            Some(n) => n,
            None => {
                problems.push(J::Str(format!(
                    "{key} must be a number of weeks from {low} to {high}"
                )));
                default as f64
            }
        };
    }
    if second_mark(source, &source.root.join("goals.yaml")) == Some(true) {
        problems.push(J::Str(mark_problem("goals.yaml")));
    }
    Some((values, problems))
}

/// `float(text)` for ASCII digits, else None: the value is not valid.
fn py_float(text: &str) -> Option<f64> {
    // The same spaces that `float()` strips: not U+001C to U+001F.
    let text = text.trim();
    // An underscore is legal only between two digits.
    let bytes = text.as_bytes();
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    let grouped = bytes
        .iter()
        .enumerate()
        .all(|(i, &b)| b != b'_' || (i > 0 && digit(i - 1) && digit(i + 1)));
    grouped
        .then(|| text.replace('_', "").parse().ok())
        .flatten()
}

/// `target_goal(today)`: the title and date of the job-search goal.
fn target_goal(source: &Io, today: i64) -> Option<Option<(J, Option<i64>)>> {
    let path = source.root.join("goals.yaml");
    // `target_settings` names a second mark.
    if second_mark(source, &path)? {
        return Some(None);
    }
    let data = source.store().read_yaml(&path, Canon::Null, true).ok()?;
    let data = or_map(Some(&data))?;
    let queue = match get(&data, "queue") {
        None | Some(Canon::Null) => match get(&data, "upcoming") {
            Some(goal) if !falsy(goal) => vec![goal.clone()],
            _ => Vec::new(),
        },
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let today = civil(today);
    let mut ahead: Option<(String, &Pairs)> = None;
    let mut undated: Option<&Pairs> = None;
    for goal in &queue {
        let Canon::Map(goal) = goal else {
            return None;
        };
        if !unique(goal) {
            return None;
        }
        let date = date_text(get(goal, "date"))?;
        if !matches!(get(goal, "kind"), Some(Canon::Str(kind)) if kind == "job-search") {
            continue;
        }
        if date.is_empty() {
            undated = undated.or(Some(goal));
        } else if date >= today && ahead.as_ref().is_none_or(|(best, _)| date < *best) {
            ahead = Some((date, goal));
        }
    }
    let Some(goal) = ahead.map(|(_, goal)| goal).or(undated) else {
        return Some(None);
    };
    let title = match get(goal, "title") {
        None => J::Null,
        Some(value) => json(value)?,
    };
    let date = Canon::Str(date_text(get(goal, "date"))?);
    Some(Some((title, day(Some(&date))?)))
}

/// A day that `date` can hold; Python raises `OverflowError` past it.
fn in_range(day: i64) -> Option<i64> {
    (day_number("0001-01-01")?..=day_number("9999-12-31")?)
        .contains(&day)
        .then_some(day)
}

fn timeline(start: i64, weeks: &[f64; 5], today: i64) -> Option<Vec<Milestone>> {
    let [notice, gap, negotiate, loop_weeks, response] = *weeks;
    let back = |from: i64, n: f64| in_range(from - (n * 7.0).round_ties_even() as i64);
    let offer = back(start, notice)?;
    let onsite = back(offer, negotiate)?;
    let screen = back(onsite, loop_weeks)?;
    let apply = back(screen, response)?;
    let mut rows = vec![
        ("apply", "Applications out to your target companies", apply),
        ("screen", "First screens done", screen),
        ("onsite", "Last onsites done", onsite),
        ("offer", "Offer signed; give notice", offer),
    ];
    if gap > 0.0 {
        rows.push((
            "leave",
            "Earliest last day at your current job (longest gap you accept)",
            back(start, gap)?,
        ));
    }
    rows.push(("start", "First day at the new job", start));
    rows.sort_by_key(|row| row.2);
    let mut seen_next = false;
    Some(
        rows.into_iter()
            .map(|(id, label, day)| {
                let state = if day < today {
                    "done"
                } else if seen_next {
                    "later"
                } else {
                    "next"
                };
                seen_next |= state == "next";
                Milestone {
                    id,
                    label,
                    day,
                    state,
                }
            })
            .collect(),
    )
}

/// `search.plan() or {}`, and its `weeks`.
fn week_plan(source: &Io) -> Option<Vec<Vec<(Canon, Canon)>>> {
    let plan = source
        .store()
        .read_json(&source.jobs("search-plan.json")?, Canon::Null, true)
        .ok()?;
    let plan = or_map(Some(&plan))?;
    list(get(&plan, "weeks"))?
        .iter()
        .map(|week| match week {
            Canon::Map(pairs) if unique(pairs) => Some(pairs.clone()),
            _ => None,
        })
        .collect()
}

fn target(source: &Io, today: i64, switch: Option<&switch::Switch>) -> Option<Target> {
    let (weeks, mut problems) = target_settings(source)?;
    let goal = target_goal(source, today);
    let goals_unread = goal.is_none();
    if goals_unread {
        problems.push(J::str("goals.yaml cannot be read"));
    }
    let (role, start) = goal.flatten().unwrap_or((J::Null, None));
    let milestones = match start {
        Some(start) => timeline(start, &weeks, today)?,
        None => Vec::new(),
    };
    let plan_end = match switch.and_then(switch::Switch::plan_end) {
        Some(day) => Some(day),
        None => match week_plan(source)?.last() {
            Some(week) => day(get(week, "to"))?,
            None => None,
        },
    };
    let offer = milestones.iter().find(|m| m.id == "offer").map(|m| m.day);
    let late = plan_end.zip(offer).map_or(0, |(end, offer)| end - offer);
    let iso = |day: Option<i64>| day.map_or(J::Null, |day| J::Str(civil(day)));
    let json = J::map(vec![
        ("role", role),
        ("start", iso(start)),
        (
            "weeks_left",
            start.map_or(J::Null, |start| {
                J::Float(py_round((start - today) as f64 / 7.0, 1))
            }),
        ),
        (
            "settings",
            J::map(
                TARGETS
                    .iter()
                    .zip(weeks)
                    .map(|(row, n)| (row.0, J::Float(n)))
                    .collect(),
            ),
        ),
        ("problems", J::List(problems)),
        (
            "milestones",
            J::List(
                milestones
                    .iter()
                    .map(|m| {
                        J::map(vec![
                            ("id", J::str(m.id)),
                            ("label", J::str(m.label)),
                            ("date", J::Str(civil(m.day))),
                            ("days", J::Int(m.day - today)),
                            ("state", J::str(m.state)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("plan_end", iso(plan_end)),
        ("plan_late_days", J::Int(late.max(0))),
    ]);
    let goals_marked = second_mark(source, &source.root.join("goals.yaml")) == Some(true);
    Some(Target {
        started: start.is_some(),
        goals_marked,
        goals_unread,
        milestones,
        json,
    })
}

// ---------- companies ----------

/// Merge application history with the current career-ops tracker.
fn applications(
    source: &Io,
    reports: &[ReportFile],
    picks: &Pairs,
) -> Option<Vec<Vec<(Canon, Canon)>>> {
    let mut apps = source
        .read_jsonl(&source.jobs("applications.jsonl")?)?
        .into_iter()
        .map(|row| match row {
            // `used_companies` reads `company` and `stage` of every row.
            Canon::Map(pairs)
                if unique(&pairs)
                    && matches!(get(&pairs, "company"), Some(Canon::Str(s)) if plain(s))
                    && matches!(get(&pairs, "stage"), Some(Canon::Str(_))) =>
            {
                Some(pairs)
            }
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    for row in tracker_stages(&source.root, reports)? {
        let tier = get(picks, &row.report).cloned().unwrap_or(Canon::Null);
        apps.push(vec![
            (Canon::Str("company".into()), Canon::Str(row.company)),
            (Canon::Str("stage".into()), Canon::Str(row.stage)),
            (Canon::Str("at".into()), Canon::Str(row.at)),
            (Canon::Str("tier".into()), tier),
            (Canon::Str("origin".into()), Canon::Str("career-ops".into())),
        ]);
    }
    Some(apps)
}

/// The newest stage of one company (`_latest_stage`).
struct Latest {
    key: String,
    company: String,
    stage: String,
    at: String,
    tier: Canon,
    origin: String,
}

fn latest_stages(rows: &[Vec<(Canon, Canon)>]) -> Option<Vec<Latest>> {
    let mut latest: Vec<Latest> = Vec::new();
    for row in rows {
        let company = text(get(row, "company"))?.trim().to_owned();
        let stage = text(get(row, "stage"))?;
        if company.is_empty() || !search::STAGES.contains(&stage.as_str()) {
            continue;
        }
        let key = company_key(&company);
        let at = text(get(row, "at"))?;
        let old = latest.iter().position(|l| l.key == key);
        if old.is_some_and(|i| at < latest[i].at) {
            continue;
        }
        let tier = match get(row, "tier") {
            Some(tier) if !falsy(tier) => tier.clone(),
            _ => old.map_or(Canon::Null, |i| latest[i].tier.clone()),
        };
        let origin = match text(get(row, "origin"))? {
            origin if origin.is_empty() => "user".to_owned(),
            origin => origin,
        };
        let row = Latest {
            key,
            company,
            stage,
            at,
            tier,
            origin,
        };
        match old {
            Some(i) => latest[i] = row,
            None => latest.push(row),
        }
    }
    Some(latest)
}

/// Read the same strategy that the Command center uses, without saving it.
pub fn strategy_snapshot(ctx: &Context, knowledge: &Path) -> Option<Canon> {
    let source = Io {
        ctx,
        root: ctx.root.clone(),
    };
    let (report_dir, report_stamp) = report_times(&source.root)?;
    let reports = report_files(&source.root)?;
    current_strategy(
        &source,
        Some(knowledge),
        &reports,
        report_dir,
        report_stamp,
        None,
    )
    .map(Canon::Map)
}

/// Compare actual cooldowns even if a tracker edit preserved the file timestamp.
fn current_cooldowns(
    source: &Io,
    reports: &[ReportFile],
    plan: &Pairs,
    apps: Option<&ApplicationRows>,
) -> Option<bool> {
    let cooldowns = get(plan, "used_this_season");
    let saved = list(cooldowns)?;
    if reports.is_empty()
        || (saved.is_empty()
            && !crate::career_ops::tracker_paths(&source.root)
                .iter()
                .any(|path| path.is_file())
            && !source.jobs("applications.jsonl")?.is_file())
    {
        return Some(saved.is_empty());
    }
    let loaded;
    let rows = match apps {
        Some(rows) => rows,
        None => {
            loaded = applications(source, reports, &[])?;
            &loaded
        }
    };
    let spent = strategy::spent(rows, crate::clock::py_now_utc(&source.root)?)?;
    // Older plans record no cooldown set. A spent company elsewhere in
    // the history does not invalidate their unrelated suggestions.
    if cooldowns.is_none() {
        let Some(Canon::Map(suggested)) = get(plan, "suggested") else {
            return Some(true);
        };
        for tier in TIERS {
            let Some(Canon::List(rows)) = get(suggested, tier) else {
                continue;
            };
            for row in rows {
                let Canon::Map(fields) = row else { continue };
                let Some(Canon::Str(company)) = get(fields, "company") else {
                    continue;
                };
                if spent.contains(&company_key(company)) {
                    return Some(false);
                }
            }
        }
        return Some(true);
    }
    let mut names = std::collections::BTreeSet::new();
    for report in reports {
        if spent.contains(&company_key(&report.company)) && report.score()?.is_some() {
            names.insert(report.company.as_str());
        }
    }
    Some(
        names.len() == saved.len()
            && saved
                .iter()
                .all(|s| matches!(s, Canon::Str(name) if names.contains(name.as_str()))),
    )
}

/// Use the saved strategy while it is current, otherwise calculate it in memory.
fn current_strategy(
    source: &Io,
    knowledge: Option<&Path>,
    reports: &[ReportFile],
    report_dir: Option<SystemTime>,
    report_stamp: Option<SystemTime>,
    inputs: Option<(&Pairs, &ApplicationRows)>,
) -> Option<Vec<(Canon, Canon)>> {
    let path = source.jobs("strategy.json")?;
    if path.is_file() {
        let saved = path.metadata().ok()?.modified().ok()?;
        let checks = source.root.join("career-ops/data/liveness-checks.tsv");
        let mut newest = report_dir.max(report_stamp);
        if checks.try_exists().ok()? {
            newest = newest.max(Some(checks.metadata().ok()?.modified().ok()?));
        }
        if newest.is_none_or(|newest| newest <= saved) {
            let plan = or_map(Some(&source.read_json(&path)?))?;
            if current_cooldowns(source, reports, &plan, inputs.map(|(_, apps)| apps))? {
                return Some(plan);
            }
        }
    } else if report_stamp.is_none() {
        return Some(Vec::new());
    }
    let plan = strategy::prepare(
        &source.root,
        source.ctx,
        knowledge?,
        reports.to_vec(),
        inputs.map(|(picks, _)| picks.to_vec()),
    )?;
    or_map(Some(&plan.into_saved_value()))
}

struct Company {
    key: String,
    name: String,
    tier: usize,
    score: f64,
    rank: f64,
    json: J,
}

/// A number or nothing; None for a value Python compares another way.
fn number(value: Option<&Canon>) -> Option<Option<f64>> {
    match value {
        Some(Canon::Int(n)) => search::int_f64(n).map(Some),
        Some(Canon::Float(x)) if x.is_finite() => Some(Some(*x)),
        Some(other) if !falsy(other) => None,
        _ => Some(None),
    }
}

fn companies(plan: &Pairs, latest: &[Latest]) -> Option<(Vec<J>, bool)> {
    let tiers = or_map(get(plan, "tiers"))?;
    let chosen = TIERS
        .iter()
        .any(|tier| get(&tiers, tier).is_some_and(|rows| !falsy(rows)));
    let pool = if chosen {
        tiers
    } else {
        or_map(get(plan, "suggested"))?
    };
    let mut rows: Vec<Company> = Vec::new();
    for (tier_at, tier) in TIERS.iter().enumerate() {
        for row in list(get(&pool, tier))? {
            let Canon::Map(row) = row else {
                return None;
            };
            if !unique(row) {
                return None;
            }
            let name = text(get(row, "company"))?;
            if name.is_empty() {
                continue;
            }
            if !plain(&name) {
                return None;
            }
            let field = |key: &str| get(row, key).map_or(Some(J::Null), json);
            let ev = match get(row, "ev") {
                Some(Canon::Int(_) | Canon::Float(_)) => number(get(row, "ev"))?,
                Some(Canon::Bool(_)) => return None,
                _ => None,
            };
            let want = number(get(row, "want"))?;
            let key = company_key(&name);
            let stage = latest.iter().find(|l| l.key == key);
            let company = Company {
                // `row["ev"] or row["want"] or 0`, then the sort's own key.
                score: ev.filter(|ev| *ev != 0.0).or(want).unwrap_or(0.0),
                rank: ev.or(want).unwrap_or(0.0),
                json: J::map(vec![
                    ("company", J::str(&name)),
                    ("tier", J::str(tier)),
                    ("title", field("title")?),
                    ("want", field("want")?),
                    ("ev", if ev.is_some() { field("ev")? } else { J::Null }),
                    ("url", field("url")?),
                    ("stage", stage.map_or(J::Null, |l| J::str(&l.stage))),
                    (
                        "expired",
                        J::Bool(get(row, "expired").is_some_and(|v| !falsy(v))),
                    ),
                ]),
                key,
                name,
                tier: tier_at,
            };
            match rows.iter().position(|old| old.key == company.key) {
                Some(i) if company.score > rows[i].score => rows[i] = company,
                Some(_) => {}
                None => rows.push(company),
            }
        }
    }
    rows.sort_by(|a, b| {
        b.rank
            .partial_cmp(&a.rank)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.tier.cmp(&b.tier))
            .then_with(|| a.name.cmp(&b.name))
    });
    Some((rows.into_iter().take(12).map(|c| c.json).collect(), chosen))
}

// ---------- openings ----------

struct Openings {
    last_scan: Option<i64>,
    pending: i64,
    json: J,
}

/// A `- [ ]` inbox line that is not struck out (`_PENDING`).
fn pending(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("- [ ]") else {
        return false;
    };
    let bare = rest.trim_start();
    let spaces = rest.chars().count() - bare.chars().count();
    spaces > 1 || (spaces == 1 && !bare.starts_with("~~"))
}

/// Latest evaluated openings, their scan date and the remaining inbox.
fn openings(
    root: &Path,
    today: i64,
    report_stamp: Option<SystemTime>,
    (files, mut unread): (Vec<ReportFile>, Vec<String>),
    picks: &Pairs,
    apps: &[Vec<(Canon, Canon)>],
) -> Option<Openings> {
    let folder = root.join("career-ops/data");
    let inbox = folder.join("pipeline.md");
    let mut newest = None;
    for file in [folder.join("scan-history.tsv"), inbox.clone()] {
        if file.is_file() {
            newest = newest.max(Some(file.metadata().ok()?.modified().ok()?));
        }
    }
    let mut waiting = 0;
    if inbox.is_file() {
        let text = std::fs::read_to_string(inbox).ok();
        let text = text.map(|text| plain_spaces(&text.replace("\r\n", "\n")));
        match text.filter(|text| report_text(text)) {
            Some(text) => waiting = text.lines().filter(|line| pending(line)).count() as i64,
            None => unread.push("career-ops/data/pipeline.md".into()),
        }
    }
    let local_day = |time| {
        let zone = when::zone(&zone_name(root)?).ok()?;
        let utc = chrono::DateTime::<chrono::Utc>::from(time).fixed_offset();
        day_number(&when::iso_seconds(&when::into(&utc, zone))[..10])
    };
    let scanned = match report_stamp {
        Some(time) => Some(local_day(time)?),
        None => None,
    };
    let last_scan = match newest {
        Some(time) => Some(local_day(time)?),
        None => scanned,
    };
    let reports = if files.is_empty() {
        Vec::new()
    } else {
        strategy::reports(root, files)?
    };
    let mut rows = Vec::new();
    if !reports.is_empty() {
        let spent = strategy::spent(apps, crate::clock::py_now_utc(root)?)?;
        for report in reports {
            if let Some(want) = report.want {
                let spent = spent.contains(&report.key);
                rows.push((spent, want, report));
            }
        }
    }
    rows.sort_by(|(a_spent, a_want, a), (b_spent, b_want, b)| {
        (*a_spent || a.expired)
            .cmp(&(*b_spent || b.expired))
            .then_with(|| b_want.total_cmp(a_want))
            .then_with(|| a.company.cmp(&b.company))
            .then_with(|| a.id.cmp(&b.id))
    });
    let total = rows.len() as i64;
    let rows = rows
        .into_iter()
        .take(8)
        .map(|(spent, want, report)| {
            let chosen = get(picks, &report.id).map_or(Some(J::Null), json)?;
            Some(J::map(vec![
                ("id", J::Str(report.id)),
                ("company", J::Str(report.company)),
                ("title", J::Str(report.title)),
                ("where", J::Str(report.location)),
                (
                    "advertised_comp",
                    report.advertised_comp.map_or(J::Null, J::Str),
                ),
                ("remote", J::Bool(false)),
                ("pay", J::Null),
                ("want", J::Float(want)),
                ("url", J::Str(report.url)),
                ("source", J::str("career-ops")),
                ("chosen", chosen),
                ("spent", J::Bool(spent)),
                ("expired", J::Bool(report.expired)),
            ]))
        })
        .collect::<Option<Vec<_>>>()?;
    let mut json = vec![
        ("scanned", scanned.map_or(J::Null, |d| J::Str(civil(d)))),
        ("days_old", scanned.map_or(J::Null, |d| J::Int(today - d))),
        (
            "scan",
            J::map(vec![
                ("date", last_scan.map_or(J::Null, |d| J::Str(civil(d)))),
                ("days_old", last_scan.map_or(J::Null, |d| J::Int(today - d))),
                ("pending", J::Int(waiting)),
            ]),
        ),
        ("total", J::Int(total)),
        (
            "by_source",
            J::map(if total == 0 {
                vec![]
            } else {
                vec![("career-ops", J::Int(total))]
            }),
        ),
        ("rows", J::List(rows)),
    ];
    if !unread.is_empty() {
        json.push(("unread", J::List(unread.into_iter().map(J::Str).collect())));
    }
    Some(Openings {
        last_scan,
        pending: waiting,
        json: J::map(json),
    })
}

// ---------- pipeline and hours ----------

#[derive(Clone)]
struct Live {
    company: String,
    stage: String,
    at: usize,
    tier: Canon,
    origin: String,
    quiet: Option<i64>,
    follow_up: bool,
}

struct Pipeline {
    prep: Option<Live>,
    follow_ups: Vec<Live>,
    /// The id and rule of the first crossed pivot line.
    crossed: Option<(String, String)>,
    json: J,
}

fn text_of(value: Option<&J>) -> Option<&str> {
    match value? {
        J::Str(text) => Some(text),
        _ => None,
    }
}

fn pipeline(source: &Io, data: &J, latest: &[Latest], today: i64) -> Option<Pipeline> {
    let mut live: Vec<(Live, J)> = Vec::new();
    for row in latest {
        let Some(at) = LIVE_STAGES.iter().position(|stage| *stage == row.stage) else {
            continue;
        };
        let stamp = Canon::Str(row.at.clone());
        let logged = search::local_day(&source.root, Some(&stamp))?;
        let quiet = logged.map(|day| today - day);
        let follow_up = quiet.is_some_and(|quiet| quiet >= 7) && row.stage != "offer";
        let json = J::map(vec![
            ("company", J::str(&row.company)),
            ("stage", J::str(&row.stage)),
            ("at", logged.map_or(J::Null, |day| J::Str(civil(day)))),
            ("tier", json(&row.tier)?),
            ("origin", J::str(&row.origin)),
            ("quiet_days", quiet.map_or(J::Null, J::Int)),
            ("follow_up", J::Bool(follow_up)),
        ]);
        live.push((
            Live {
                company: row.company.clone(),
                stage: row.stage.clone(),
                at,
                tier: row.tier.clone(),
                origin: row.origin.clone(),
                quiet,
                follow_up,
            },
            json,
        ));
    }
    live.sort_by(|(a, _), (b, _)| {
        b.at.cmp(&a.at)
            .then(a.quiet.unwrap_or(9999).cmp(&b.quiet.unwrap_or(9999)))
            .then_with(|| a.company.cmp(&b.company))
    });
    // Select actions from the whole pipeline before limiting the table.
    let prep_index = live.iter().position(|(job, _)| {
        matches!(job.stage.as_str(), "screen" | "onsite") && job.quiet.is_some_and(|q| q <= 14)
    });
    const LIMIT: usize = 12;
    let omitted = live.len().saturating_sub(LIMIT);
    let mut due: Vec<_> = live
        .iter()
        .enumerate()
        .filter_map(|(i, (job, _))| job.follow_up.then_some(i))
        .collect();
    // A stable sort keeps table order for equal waits.
    due.sort_by_key(|&i| std::cmp::Reverse(live[i].0.quiet));
    due.truncate(2);
    let prep = prep_index.map(|i| live[i].0.clone());
    let follow_ups = due.iter().map(|&i| live[i].0.clone()).collect();
    let J::List(lines) = data.get("lines")? else {
        return None;
    };
    let mut tripped: Vec<J> = lines
        .iter()
        .filter(|line| matches!(line.get("tripped"), Some(J::Bool(true))))
        .cloned()
        .collect();
    let crossed = match tripped.first() {
        Some(line) => Some((
            text_of(line.get("id"))?.to_owned(),
            text_of(line.get("rule"))?.to_owned(),
        )),
        None => None,
    };
    // The page renders notices here. Only actual pivot lines can trigger a review.
    if omitted > 0 {
        let plural = if omitted == 1 { "" } else { "s" };
        tripped.push(J::map(vec![
            ("id", J::str("more-applications")),
            ("rule", J::Str(format!("{omitted} more application{plural}. See the career-ops tracker and jobs/applications.jsonl for all entries."))),
        ]));
    }
    // A recent interview can need both prep and a follow-up. Reserve it once.
    let mut reserved = due;
    if let Some(i) = prep_index.filter(|i| !reserved.contains(i)) {
        reserved.push(i);
    }
    let mut remaining = LIMIT - reserved.len();
    let mut rows = Vec::new();
    for (i, (_, row)) in live.into_iter().enumerate() {
        if !reserved.contains(&i) {
            if remaining == 0 {
                continue;
            }
            remaining -= 1;
        }
        rows.push(row);
    }
    let json = J::map(vec![
        ("funnel", data.get("funnel")?.clone()),
        (
            "rates",
            J::map(
                ["applied-to-screen", "screen-to-onsite", "onsite-to-offer"]
                    .into_iter()
                    .map(|key| {
                        (
                            key,
                            search::observed_value(data, key)
                                .cloned()
                                .unwrap_or(J::Null),
                        )
                    })
                    .collect(),
            ),
        ),
        ("status", data.get("status")?.clone()),
        ("lines", J::List(tripped)),
        ("live", J::List(rows)),
    ]);
    Some(Pipeline {
        prep,
        follow_ups,
        crossed,
        json,
    })
}

/// `_plain_number(value)`: the number in range, else Python's message.
fn plain_number(value: &Canon, name: &str, low: f64, high: f64) -> Option<Result<f64, String>> {
    let number = match value {
        // `float(n)`: nearest, and too large for a float is no number.
        Canon::Int(n) => match n.to_string().parse::<f64>() {
            Ok(x) if x.is_finite() => x,
            _ => return Some(Err(format!("{name} must be a number"))),
        },
        Canon::Float(x) => *x,
        Canon::Str(text) => match py_float(&careerbrew_policy::text::ascii_digits(text)) {
            Some(x) => x,
            None => return Some(Err(format!("{name} must be a number"))),
        },
        _ => return Some(Err(format!("{name} must be a number"))),
    };
    if number.is_finite() && (low..=high).contains(&number) {
        return Some(Ok(number));
    }
    // `f"{100_000_000:g}"` has an exponent.
    let shown = |n: f64| {
        if n == 100_000_000.0 {
            Some("1e+08".to_owned())
        } else {
            fmt_g(n)
        }
    };
    Some(Err(format!(
        "{name} must be between {} and {}",
        shown(low)?,
        shown(high)?
    )))
}

fn yearly_pay(value: &Canon) -> Option<Result<f64, String>> {
    let one = |v: &Canon| plain_number(v, "current_pay_cad_year", 0.0, 100_000_000.0);
    let Canon::List(pair) = value else {
        return one(value);
    };
    let [low, high] = pair.as_slice() else {
        return Some(Err(
            "current_pay_cad_year must be a number or a [low, high] pair".into(),
        ));
    };
    let low = match one(low)? {
        Ok(low) => low,
        Err(why) => return Some(Err(why)),
    };
    Some(match one(high)? {
        Ok(high) if low > high => {
            Err("current_pay_cad_year: the low end is above the high end".into())
        }
        Ok(high) => Ok((low + high) / 2.0),
        Err(why) => Err(why),
    })
}

/// One `key: [` line and no more: PyYAML cannot read that either.
fn opens_a_flow_and_ends(text: &str) -> bool {
    let text = text.trim();
    (text.ends_with(": [") || text.ends_with(": {")) && !text.contains(['\n', '"', '\'', '#'])
}

/// `income_per_hour()`: the ratio, or why there is none. The messages name
/// keys, never values. None where the file cannot be read here.
pub fn income_per_hour(source: &Io) -> Option<Result<f64, String>> {
    let path = source.jobs("preferences-2027.yaml")?;
    let text = source.store().read_text(&path, None, false).ok()?;
    if text
        .as_deref()
        .is_some_and(careerbrew_vault::json_yaml::stray_mark)
    {
        return Some(Err(format!(
            "income-per-hour: {} (careerbrew data edit {PREFERENCES})",
            mark_problem(PREFERENCES)
        )));
    }
    let prefs = match text.as_deref().map(careerbrew_vault::pyyaml_read::read) {
        None => Canon::Null,
        Some(Ok(value)) => value,
        // PyYAML may read a text the reader refuses: it stays with Python.
        Some(Err(why)) => {
            let open = text.as_deref().is_some_and(opens_a_flow_and_ends);
            if matches!(why, NoValue::Refused(_)) && !open {
                return None;
            }
            return Some(Err(format!(
                "income-per-hour: {PREFERENCES} is not valid YAML"
            )));
        }
    };
    let set = "set current_pay_cad_year and current_hours_week there";
    let prefs = match prefs {
        Canon::Null => {
            let why = if path.exists() {
                format!("{PREFERENCES} is empty; {set}")
            } else {
                format!("no {PREFERENCES} in your data folder; {set}")
            };
            return Some(Err(format!(
                "income-per-hour: {why} (careerbrew data edit {PREFERENCES})"
            )));
        }
        // The reader keeps one value for a repeated key, as PyYAML does.
        Canon::Map(pairs) => pairs,
        _ => {
            return Some(Err(format!(
                "income-per-hour: {PREFERENCES} must hold keys and values"
            )))
        }
    };
    let held = |key: &str| get(&prefs, key).filter(|v| !matches!(v, Canon::Null));
    let (Some(pay), Some(hours)) = (held("current_pay_cad_year"), held("current_hours_week"))
    else {
        let key = if held("current_pay_cad_year").is_none() {
            "current_pay_cad_year"
        } else {
            "current_hours_week"
        };
        return Some(Err(format!(
            "income-per-hour: {key} is missing in {PREFERENCES}"
        )));
    };
    let value = || -> Option<Result<f64, String>> {
        macro_rules! or_why {
            ($read:expr) => {
                match $read {
                    Ok(value) => value,
                    Err(why) => return Some(Err(why)),
                }
            };
        }
        let pay = or_why!(yearly_pay(pay)?);
        let hours = or_why!(plain_number(hours, "current_hours_week", 0.0, 168.0)?);
        let weeks = match held("working_weeks_year") {
            Some(weeks) => or_why!(plain_number(weeks, "working_weeks_year", 1.0, 52.0)?),
            None => 48.0,
        };
        if hours < 1.0 {
            return Some(Err("income-per-hour: current_hours_week is below 1; hours worked a week must be 1 or more".into()));
        }
        if pay <= 0.0 {
            return Some(Err(
                "income-per-hour: current_pay_cad_year is 0; yearly pay must be above 0".into(),
            ));
        }
        Some(Ok(py_round(pay / (hours * weeks), 2)))
    };
    value()
}

struct Hours {
    set: bool,
    week: f64,
    plan: f64,
    json: J,
}

fn hours(source: &Io, data: &J) -> Option<Hours> {
    let values = data.get("values")?;
    let (total, week) = (values.get("hours-total")?, values.get("hours-week")?);
    let target = data.get("baseline")?.get("target_hours")?;
    let pace = data.get("pace")?;
    let used = if target.num() == 0.0 {
        J::Null
    } else {
        J::Float(py_round(total.num() / target.num() * 100.0, 1))
    };
    let income = match income_per_hour(source)? {
        Ok(value) => J::map(vec![("value", J::Float(value)), ("why", J::Null)]),
        Err(why) => J::map(vec![("value", J::Null), ("why", J::Str(why))]),
    };
    let set = data.get("set")?;
    // Python's pace never passes the weekly limit.
    let (mut plan, cap) = (pace.get("plan")?, pace.get("cap")?);
    if cap.num() < plan.num() {
        plan = cap;
    }
    let json = J::map(vec![
        ("week", week.clone()),
        ("plan", plan.clone()),
        ("cap", cap.clone()),
        ("total", total.clone()),
        ("target_total", target.clone()),
        ("used_pct", used),
        ("weeks_elapsed", data.get("weeks_elapsed")?.clone()),
        ("started", data.get("started")?.clone()),
        ("set", set.clone()),
        ("income_per_hour", income),
    ]);
    Some(Hours {
        set: matches!(set, J::Bool(true)),
        week: week.num(),
        plan: plan.num(),
        json,
    })
}

// ---------- the next 3 actions ----------

/// The keys every action has, in Python's order.
fn action(id: &str, what: &str, why: &str, command: J, link: J) -> Vec<(String, J)> {
    [
        ("id", J::str(id)),
        ("do", J::str(what)),
        ("why", J::str(why)),
        ("command", command),
        ("link", link),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

/// `_plan_step(today)`: the first step of the week plan's current week.
fn plan_step(source: &Io, today: i64, done: f64, planned: f64) -> Option<Option<J>> {
    for week in week_plan(source)? {
        let (lo, hi) = (day(get(&week, "from"))?, day(get(&week, "to"))?);
        let now = lo
            .zip(hi)
            .is_some_and(|(lo, hi)| (lo..=hi).contains(&today));
        let steps = get(&week, "steps").filter(|steps| !falsy(steps));
        let (true, Some(steps)) = (now, steps) else {
            continue;
        };
        let Canon::List(steps) = steps else {
            return None;
        };
        let Some(Canon::Map(step)) = steps.first() else {
            return None;
        };
        // A step key named `week` or `phase` would replace the week's own.
        if !unique(step) || get(step, "week").is_some() || get(step, "phase").is_some() {
            return None;
        }
        if done >= planned {
            return Some(None);
        }
        let number = match get(&week, "week") {
            Some(Canon::Int(n)) => n.to_string(),
            _ => return None,
        };
        let (Some(Canon::Str(phase)), Some(Canon::Str(what))) =
            (get(&week, "phase"), get(step, "do"))
        else {
            return None;
        };
        let why = format!(
            "week {number} ({phase}): {} of {} planned hours done",
            search::fmt_g_any(done)?,
            search::fmt_g_any(planned)?
        );
        let command = get(step, "command").map_or(Some(J::Null), json)?;
        return Some(Some(J::Map(action(
            "plan-step",
            what,
            &why,
            command,
            J::Null,
        ))));
    }
    Some(None)
}

/// `next_actions`: the first three actions in priority order.
#[allow(clippy::too_many_arguments)]
fn next_actions(
    source: &Io,
    today: i64,
    target: &Target,
    pipeline: &Pipeline,
    hours: &Hours,
    openings: &Openings,
    chosen: bool,
    picked: i64,
    news: Option<&news::News>,
    switch: Option<&switch::Switch>,
) -> Option<Vec<J>> {
    let mut out = Vec::new();
    if let Some(live_job) = &pipeline.prep {
        let (stage, quiet) = (&live_job.stage, live_job.quiet?);
        let mut row = action(
            &format!("prep-{}", careerbrew_tutor::casefold(&live_job.company)),
            &format!("Prep for {} {stage}", live_job.company),
            &format!("{stage} logged {quiet} day(s) ago: run career-ops interview-prep, then careerbrew drills"),
            J::str("careerbrew ops mode interview-prep"),
            J::Null,
        );
        row.push(("skill".into(), J::str("careerbrew-interview-drill")));
        out.push(J::Map(row));
    }
    if !target.started && target.goals_marked {
        out.push(J::Map(action(
            "target",
            "Delete the second byte-order mark in goals.yaml",
            "the job-search goal is not read until then",
            J::str("careerbrew data edit goals.yaml"),
            J::Null,
        )));
    } else if !target.started && target.goals_unread {
        out.push(J::Map(action(
            "target",
            "Fix goals.yaml",
            "the job-search goal cannot be read until then",
            J::str("careerbrew data edit goals.yaml"),
            J::Null,
        )));
    } else if !target.started {
        out.push(J::Map(action(
            "target",
            "Set your target: a job-search goal with the day the new job starts",
            "the timeline plans back from that day",
            J::str("careerbrew goals set \"<role>\" --kind job-search --date <YYYY-MM-DD>"),
            J::str("#/goals"),
        )));
    }
    if !hours.set {
        out.push(J::Map(action(
            "start",
            "Start the search clock and the week plan",
            "hours, the funnel, and the pivot lines count from the start day",
            J::str("careerbrew jobs plan --start <YYYY-MM-DD>"),
            J::Null,
        )));
    }
    if let Some((id, rule)) = &pipeline.crossed {
        out.push(J::Map(action(
            &format!("line-{id}"),
            "Review the approach: a pivot line is crossed",
            rule,
            J::str("careerbrew jobs week"),
            J::Null,
        )));
    }
    if let Some(switch) = switch {
        out.extend(switch.actions(today)?);
    }
    let due = target
        .milestones
        .iter()
        .find(|m| m.state == "next" && m.day - today <= 14 && m.id != "start");
    if let Some(due) = due {
        let mut row = action(
            &format!("milestone-{}", due.id),
            due.label,
            &format!("due in {} day(s) on the timeline", due.day - today),
            J::Null,
            J::Null,
        );
        row.push(("date".into(), J::Str(civil(due.day))));
        out.push(J::Map(row));
    }
    for live_job in &pipeline.follow_ups {
        let command = if live_job.origin == "career-ops" {
            "careerbrew ops mode followup".to_owned()
        } else {
            let tier = match text(Some(&live_job.tier))? {
                tier if tier.is_empty() => "target".to_owned(),
                tier => tier,
            };
            format!(
                "careerbrew jobs log {} {tier} <stage>",
                repr(&live_job.company)
            )
        };
        out.push(J::Map(action(
            &format!(
                "follow-up-{}",
                careerbrew_tutor::casefold(&live_job.company)
            ),
            &format!("Follow up with {}", live_job.company),
            &format!(
                "{} with no change for {} days",
                live_job.stage, live_job.quiet?
            ),
            J::Str(command),
            J::Null,
        )));
    }
    let age = openings.last_scan.map(|day| today - day);
    if openings.pending > 0 {
        let n = openings.pending;
        out.push(J::Map(action(
            "evaluate",
            &format!(
                "Evaluate {n} new posting{} from the last scan",
                if n == 1 { "" } else { "s" }
            ),
            "the scan left them unscored in career-ops's inbox (data/pipeline.md)",
            J::str("careerbrew ops mode pipeline"),
            J::Null,
        )));
    } else if age.is_none_or(|age| age >= 7) {
        let why = match age {
            Some(age) => format!("the last career-ops scan is {age} days old"),
            None => "no career-ops scan yet".to_owned(),
        };
        out.push(J::Map(action(
            "scan",
            "Scan for new openings and evaluate them",
            &why,
            J::str("careerbrew ops run scan"),
            J::Null,
        )));
    }
    if !chosen && !switch.is_some_and(|switch| switch.ranked) {
        let row = if picked > 0 {
            action(
                "choose",
                "Re-plan the season with the jobs you chose",
                &format!("{picked} chosen job(s) are not in the strategy yet"),
                J::str("careerbrew jobs strategy"),
                J::Null,
            )
        } else {
            action(
                "choose",
                "Choose your target companies and their tiers",
                "the ranking shows only suggestions until you choose",
                J::Null,
                J::str("#/jobs"),
            )
        };
        out.push(J::Map(row));
    }
    if switch.and_then(switch::Switch::plan_end).is_none() {
        out.extend(plan_step(source, today, hours.week, hours.plan)?);
    }
    if news.is_none_or(|news| news.age >= 7) {
        let why = news.map_or_else(
            || "no news page yet".to_owned(),
            |news| format!("the last one is {} days old", news.age),
        );
        let mut row = action(
            "news",
            "Refresh this week's job news",
            &why,
            J::Null,
            J::Null,
        );
        row.push(("skill".into(), J::str("careerbrew-job-hunt")));
        out.push(J::Map(row));
    }
    out.truncate(3);
    Some(out)
}
