//! Saved job-switch shortlists and study plans for the command center.

use super::{action, civil, day_number, get, Io, J};
use crate::search::{self, fmt_g_any};
use crate::search::{falsy, py_day, Parsed2};
use crate::stored::py_round;
use careerbrew_policy::outputs::cut;
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::json_yaml::json_read;
use chrono::{Datelike, NaiveDate, Weekday};
use std::collections::BTreeSet;
use std::path::Path;

const CANADA: [&str; 4] = ["yes", "region", "ask", "no"];
const FIT: [&str; 5] = ["pay", "ai", "dev", "world", "remote"];
const COMPANY_TEXT: [&str; 16] = [
    "role",
    "fit_note",
    "where_remote",
    "canada_label",
    "canada_note",
    "evidence",
    "when",
    "pay",
    "rounds",
    "judge",
    "ai",
    "prep",
    "story",
    "next",
    "stage",
    "loop_source_kind",
];
const LOOP: [(&str, &str); 3] = [
    ("system_design", "system design"),
    ("behavioral", "behavioral (scope and influence)"),
    ("deep_dive", "technical deep dive"),
];
const RULE: &str = "Goal fit = Pay + AI + Dev (developer tools) + World (helps the world or creativity) + Remote (remote-first), 0 to 2 points each; Pay 0? means pay is not posted. A company with no matching post today ranks below the rest, and one whose posted pay is under your floor ranks last. Ties: pay, then AI, then name.";

fn field<'a>(value: &'a Canon, field: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    get(pairs, field)
}

fn rows<'a>(value: &'a Canon, key: &str) -> &'a [Canon] {
    match field(value, key) {
        Some(Canon::List(values)) => values,
        _ => &[],
    }
}

fn text(value: &Canon, key: &str) -> String {
    let field = match field(value, key) {
        Some(Canon::Str(s)) => s.clone(),
        Some(Canon::Int(n)) => n.to_string(),
        Some(Canon::Float(n)) => crate::py::float_repr(*n),
        _ => return String::new(),
    };
    field
        .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Keep checks, ordering and links on the complete normalized value.
fn shown(value: &Canon, key: &str, terms: &[String]) -> String {
    cut(&text(value, key), 600, terms)
}

fn as_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else { return None };
    n.to_string().parse().ok()
}

/// `_day(value)`: `date.fromisoformat(str(value)[:10])`, or no day.
fn day_of(value: &Canon) -> Option<Option<i64>> {
    let text = match value {
        Canon::Str(text) => text.chars().take(10).collect::<String>(),
        Canon::Int(n) => n.to_string().chars().take(10).collect(),
        // From 1e7 to 1e16 Rust and Python spell a number the same way.
        Canon::Float(x) => format!("{x:?}").chars().take(10).collect(),
        _ => return Some(None),
    };
    match iso_date(text.as_bytes()) {
        Some(day) => Some(Some(day_number(&day.format("%Y-%m-%d").to_string())?)),
        None => Some(None),
    }
}

/// `date.fromisoformat` of CPython 3.12: `YYYY-MM-DD`, `YYYYMMDD` and the week
/// forms `YYYY-Www-d`, `YYYYWwwd`, `YYYY-Www`. It reads 7, 8 or 10 bytes and
/// does not look past the last field. None: Python raises `ValueError`.
fn iso_date(text: &[u8]) -> Option<NaiveDate> {
    fn number(text: &[u8], at: &mut usize, len: usize) -> Option<u32> {
        let digits = text.get(*at..*at + len)?;
        *at += len;
        digits.iter().try_fold(0, |sum, b| {
            b.is_ascii_digit().then(|| sum * 10 + u32::from(b - b'0'))
        })
    }
    if !matches!(text.len(), 7 | 8 | 10) {
        return None;
    }
    let mut at = 0;
    let year = i32::try_from(number(text, &mut at, 4)?).ok()?;
    let dashed = text.get(at) == Some(&b'-');
    at += usize::from(dashed);
    let dash = |at: &mut usize| {
        let found = !dashed || text.get(*at) == Some(&b'-');
        *at += usize::from(dashed);
        found.then_some(())
    };
    let day = if text.get(at) == Some(&b'W') {
        at += 1;
        let week = number(text, &mut at, 2)?;
        let weekday = if at < text.len() {
            dash(&mut at)?;
            number(text, &mut at, 1)?
        } else {
            1
        };
        let weekday = Weekday::try_from(u8::try_from(weekday.checked_sub(1)?).ok()?).ok()?;
        NaiveDate::from_isoywd_opt(year, week, weekday)?
    } else {
        let month = number(text, &mut at, 2)?;
        dash(&mut at)?;
        NaiveDate::from_ymd_opt(year, month, number(text, &mut at, 2)?)?
    };
    // Python holds the years 1 to 9999.
    (year >= 1 && (1..=9999).contains(&day.year())).then_some(day)
}

/// `_day(row.get(key)) if row.get(key) else None`.
fn saved_day(value: &Canon, key: &str) -> Option<Option<i64>> {
    match field(value, key) {
        Some(value) if !falsy(value) => day_of(value),
        _ => Some(None),
    }
}

fn date(day: Option<i64>) -> J {
    day.map_or(J::Null, |day| J::Str(civil(day)))
}

fn link(value: &Canon, key: &str) -> J {
    let url = text(value, key);
    if url.starts_with("https://") {
        J::Str(url)
    } else {
        J::Null
    }
}

fn texts<'a>(value: &Canon, keys: &'a [&'a str], terms: &[String]) -> Vec<(&'a str, J)> {
    keys.iter()
        .map(|&key| (key, J::Str(shown(value, key, terms))))
        .collect()
}

fn cell(text: &str, terms: &[String]) -> String {
    let mut words = text.split_whitespace();
    let prefix = words.by_ref().take(15).collect::<Vec<_>>();
    if words.next().is_none() {
        text.to_owned()
    } else {
        let head = prefix.join(" ");
        format!("{} …", cut(text, head.chars().count(), terms))
    }
}

struct Company {
    row: Vec<(String, J)>,
    name: String,
    status: usize,
    ask_by: Option<i64>,
    missing_pay: bool,
    missing_post: bool,
    score: i64,
    pay: i64,
    ai: i64,
}

/// `_company()`: the row, or the name of the part that is missing or wrong.
/// The outer None hands over.
fn company(
    raw: &Canon,
    index: usize,
    terms: &[String],
    problems: &mut Vec<J>,
) -> Option<Result<Company, &'static str>> {
    let name = text(raw, "company");
    if name.is_empty() {
        return Some(Err("company"));
    }
    let Some(mut score_by) = fit_points(raw) else {
        return Some(Err("fit"));
    };
    let Some(Canon::Str(canada)) = field(raw, "canada") else {
        return Some(Err("canada"));
    };
    let Some(status) = CANADA.iter().position(|&label| label == canada) else {
        return Some(Err("canada"));
    };
    let pay_known = matches!(field(raw, "pay_known"), Some(Canon::Bool(true)));
    if !pay_known {
        score_by[0] = 0;
    }
    let score = score_by.iter().sum();
    let mut row = vec![
        ("company", J::Str(cut(&name, 600, terms))),
        (
            "fit",
            J::map(
                FIT.into_iter()
                    .zip(score_by.into_iter().map(J::Int))
                    .collect(),
            ),
        ),
        ("score", J::Int(score)),
        ("canada", J::str(canada)),
        ("pay_known", J::Bool(pay_known)),
    ];
    row.extend(texts(raw, &COMPANY_TEXT, terms));
    let proof = link(raw, "canada_url");
    if status < 2 && matches!(proof, J::Null) {
        problems.push(J::Str(format!(
            "companies[{index}]: canada_url is missing or not an https link"
        )));
    }
    row.push(("canada_url", proof));
    row.push(("loop_source", link(raw, "loop_source")));
    let ask_by = saved_day(raw, "ask_by")?;
    for key in ["post_date", "ask_by", "checked"] {
        row.push((key, date(saved_day(raw, key)?)));
    }
    let (mut missing_post, mut missing_pay) = (false, false);
    let known = match field(raw, "misses") {
        None => true,
        Some(Canon::List(misses)) => misses.iter().all(|miss| match miss {
            Canon::Str(key) if key == "post" => {
                missing_post = true;
                true
            }
            Canon::Str(key) if key == "pay" => {
                missing_pay = true;
                true
            }
            _ => false,
        }),
        Some(_) => false,
    };
    if !known {
        (missing_post, missing_pay) = (false, false);
        problems.push(J::Str(format!("companies[{index}]: misses is wrong")));
    }
    let misses = [("post", missing_post), ("pay", missing_pay)]
        .into_iter()
        .filter(|(_, missing)| *missing)
        .map(|(name, _)| J::str(name))
        .collect();
    row.push(("misses", J::List(misses)));
    row.push((
        "where_remote_cell",
        J::Str(cell(&shown(raw, "where_remote", terms), terms)),
    ));
    row.push(("when_cell", J::Str(cell(&shown(raw, "when", terms), terms))));
    Some(Ok(Company {
        row: row.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        name,
        status,
        ask_by,
        missing_pay,
        missing_post,
        score,
        pay: score_by[0],
        ai: score_by[1],
    }))
}

/// `_fit()`: five whole points from 0 to 2.
fn fit_points(raw: &Canon) -> Option<[i64; FIT.len()]> {
    let fit = field(raw, "fit")?;
    let mut points = [0; FIT.len()];
    for (point, key) in points.iter_mut().zip(FIT) {
        *point = as_int(field(fit, key)?)?;
        if !(0..=2).contains(point) {
            return None;
        }
    }
    Some(points)
}

struct Week {
    number: i64,
    start: i64,
    stage: String,
    main: String,
    side: String,
    check: String,
    /// None: the planned hours are missing or not above 0.
    hours: Option<J>,
    current: bool,
}

impl Week {
    /// `_week()`: `Some(None)` is a broken row. None hands over.
    fn read(raw: &Canon, today: i64, terms: &[String]) -> Option<Option<Self>> {
        let start = match field(raw, "date") {
            Some(value) => day_of(value)?,
            None => None,
        };
        let (Some(start), Some(Canon::Int(number))) = (start, field(raw, "week")) else {
            return Some(None);
        };
        // A week number past `i64` makes the row broken.
        let Ok(number) = number.to_string().parse() else {
            return Some(None);
        };
        // `timedelta` overflows past the last year that Python holds.
        if start > day_number("9999-12-01")? {
            return None;
        }
        let hours = match field(raw, "hours") {
            // Past `i64` it is not read; `weeks` names it.
            Some(Canon::Int(n)) => n.to_string().parse().ok().map(J::Int),
            Some(Canon::Float(n)) if n.is_finite() => Some(J::Float(*n)),
            _ => None,
        }
        .filter(|hours| hours.num() > 0.0);
        Some(Some(Self {
            number,
            start,
            stage: shown(raw, "stage", terms),
            main: shown(raw, "main", terms),
            side: shown(raw, "side", terms),
            check: shown(raw, "check", terms),
            hours,
            current: (start..start + 7).contains(&today),
        }))
    }

    fn planned(&self) -> f64 {
        self.hours.as_ref().map_or(0.0, J::num)
    }

    fn json(&self) -> J {
        J::map(vec![
            ("week", J::Int(self.number)),
            ("date", date(Some(self.start))),
            ("stage", J::str(&self.stage)),
            ("main", J::str(&self.main)),
            ("side", J::str(&self.side)),
            ("check", J::str(&self.check)),
            ("hours", self.hours.clone().unwrap_or(J::Null)),
            ("now", J::Bool(self.current)),
        ])
    }
}

/// Text past what careerbrew reads: deep nesting, a very long number or
/// serde's own key.
fn past_limits(text: &str) -> bool {
    let (mut depth, mut digits, mut quoted, mut escaped) = (0_i32, 0_usize, false, false);
    for byte in text.bytes() {
        if quoted {
            quoted = escaped || byte != b'"';
            escaped = !escaped && byte == b'\\';
            continue;
        }
        digits = if byte.is_ascii_digit() { digits + 1 } else { 0 };
        match byte {
            b'"' => quoted = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth > 100 || digits > 4000 {
            return true;
        }
    }
    text.contains("$serde_json")
}

const BROKEN: &str = "the file is not a version 1 job-switch object";
const PAST_LIMITS: &str = "the file is not read: remove nesting deeper than 100 levels, numbers longer than 4000 digits, a broken \\u escape or the text $serde_json";

/// `_load()`: one version 1 job-switch object, else why it is not read.
/// None: Python fails on it.
fn read_file(source: &Io, path: &Path) -> Option<Result<Canon, &'static str>> {
    let text = match source.store().read_text(path, None, true) {
        Ok(Some(text)) => text,
        Ok(None) | Err(StoreError::Utf8) => return Some(Err(BROKEN)),
        Err(_) => return None,
    };
    let end = text
        .char_indices()
        .nth(2_000_000)
        .map_or(text.len(), |c| c.0);
    let text = &text[..end];
    if past_limits(text) {
        // Python names any text that holds no object as broken, however deep.
        let object = text
            .trim_start_matches([' ', '\t', '\n', '\r'])
            .starts_with('{');
        return Some(Err(if object { PAST_LIMITS } else { BROKEN }));
    }
    let Ok(value) = json_read(text) else {
        // A surrogate escape with no partner is one way to get here.
        let surrogate = text.contains("\\ud") || text.contains("\\uD");
        return Some(Err(if surrogate { PAST_LIMITS } else { BROKEN }));
    };
    // Python's `== 1` also takes `1.0` and `true`.
    let version = match field(&value, "version") {
        Some(Canon::Int(n)) => n.to_string() == "1",
        Some(Canon::Float(n)) => *n == 1.0,
        Some(Canon::Bool(flag)) => *flag,
        _ => false,
    };
    Some(version.then_some(value).ok_or(BROKEN))
}

/// An in-memory view of the file and the plan values needed by the other blocks.
pub(super) struct Switch {
    pub json: J,
    weeks: Vec<Week>,
    before_start: String,
    pub ranked: bool,
    broken_weeks: bool,
    age: i64,
    overdue: usize,
}

impl Switch {
    pub fn plan_end(&self) -> Option<i64> {
        self.weeks.last().map(|week| week.start + 6)
    }

    pub fn target(&self, today: i64) -> Option<search::Plan> {
        // `search.plan_target()`: one broken or hourless week keeps the 3x target.
        if self.broken_weeks || self.weeks.iter().any(|w| w.hours.is_none()) {
            return None;
        }
        let first = self.weeks.first()?;
        let pace = self
            .weeks
            .iter()
            .rfind(|w| w.start <= today)
            .unwrap_or(first);
        Some(search::Plan {
            start: first.start,
            end: self.plan_end()? + 1,
            weeks: self.weeks.len() as f64,
            hours: py_round(self.weeks.iter().map(Week::planned).sum(), 1),
            pace: pace.planned(),
        })
    }

    pub fn actions(&self, today: i64) -> Option<Vec<J>> {
        let mut actions = Vec::new();
        if let Some(week) = self.weeks.iter().find(|week| week.current) {
            let mut why = Vec::new();
            if !week.stage.is_empty() {
                why.push(week.stage.clone());
            }
            if !week.check.is_empty() {
                why.push(format!("done when: {}", week.check));
            }
            if let Some(hours) = &week.hours {
                why.push(format!("{} h planned", fmt_g_any(hours.num())?));
            }
            actions.push(J::Map(action(
                "study-week",
                &format!("Study week {}: {}", week.number, week.main),
                &why.join("; "),
                J::Null,
                J::Null,
            )));
        } else if let Some(first) = self.weeks.first().filter(|week| week.start > today) {
            let why = if self.before_start.is_empty() {
                "the study plan below starts on this day"
            } else {
                &self.before_start
            };
            let mut row = action(
                "study-start",
                "Get ready: your study plan starts soon",
                why,
                J::Null,
                J::Null,
            );
            row.push(("date".into(), date(Some(first.start))));
            actions.push(J::Map(row));
        }
        let mut why = Vec::new();
        if self.overdue > 0 {
            let plural = if self.overdue == 1 { "" } else { "s" };
            why.push(format!(
                "{} ask-by or open-question date{plural} passed",
                self.overdue
            ));
        }
        if self.age >= 7 {
            why.push(format!("the shortlist is {} days old", self.age));
        }
        if !why.is_empty() {
            let mut row = action(
                "recheck",
                "Re-check the shortlist: postings, ask-by dates and open questions",
                &why.join("; "),
                J::Null,
                J::Null,
            );
            row.push(("skill".into(), J::str("careerbrew-company-shortlist")));
            actions.push(J::Map(row));
        }
        Some(actions)
    }
}

pub(super) fn read(
    source: &Io,
    today: i64,
    terms: &[String],
    check_measurement: impl Fn(&str) -> Option<Option<&'static str>>,
) -> Option<Option<Switch>> {
    let folder = source.root.join("out/reports");
    if !folder.exists() {
        return Some(None);
    }
    let mut files = Vec::new();
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let name = name.to_str()?;
        let Some(label) = name
            .strip_prefix("job-switch-")
            .and_then(|name| name.strip_suffix(".json"))
        else {
            continue;
        };
        if label.len() != 10
            || !label.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 4 | 7) {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
        {
            continue;
        }
        files.push((label.to_owned(), entry.path()));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut real = Vec::new();
    for (label, path) in files {
        match py_day(&label)? {
            Parsed2::Day(_) => real.push((label, path)),
            Parsed2::Bad => problems.push(J::Str(format!("job-switch-{label}.json: the date in its name is not a real day, so it is not read"))),
        }
    }
    let mut files = real;
    let Some((label, newest)) = files.pop() else {
        return Some((!problems.is_empty()).then(|| Switch::unread(None, today, problems)));
    };
    let recent = match read_file(source, &newest)? {
        Ok(recent) => recent,
        Err(why) => {
            problems.push(J::str(why));
            return Some(Some(Switch::unread(Some(&label), today, problems)));
        }
    };
    let mut plan_problems = Vec::new();
    // None hands over; `Some(None)`: nothing to borrow.
    let borrow = |marker, problems: &mut Vec<J>, kind| {
        if !rows(&recent, marker).is_empty() {
            return Some(None);
        }
        for (day, path) in files.iter().rev() {
            let old = match read_file(source, path)? {
                Ok(old) => old,
                // Python reads past these limits, so the skip is said.
                Err(why) => {
                    if why == PAST_LIMITS {
                        problems.push(J::Str(format!("job-switch-{day}.json: {why}")));
                    }
                    continue;
                }
            };
            if !rows(&old, marker).is_empty() {
                let name = format!("job-switch-{day}.json");
                problems.push(J::Str(match kind {
                    "companies" => format!("it has no companies, so they come from {name}: copy them into this file"),
                    _ => format!("it has no study plan, so the plan comes from {name}: copy that plan into this file"),
                }));
                return Some(Some((day.as_str(), old)));
            }
        }
        Some(None)
    };
    let earlier_companies = borrow("companies", &mut problems, "companies")?;
    let earlier_plan = borrow("weeks", &mut plan_problems, "plan")?;
    // Keep the newest file for repair instructions, but date the companies themselves.
    let (checked, shortlist) = earlier_companies
        .as_ref()
        .map_or((label.as_str(), &recent), |(day, file)| (*day, file));
    let study = earlier_plan.as_ref().map_or(&recent, |(_, file)| file);
    let mut counts = [0_i64; CANADA.len()];
    let mut names = BTreeSet::new();
    let mut ranked = Vec::new();
    let mut ask = Vec::new();
    let mut excluded = Vec::new();
    for (i, row) in rows(shortlist, "companies").iter().enumerate() {
        let row = match company(row, i, terms, &mut problems)? {
            Ok(row) => row,
            Err(part) => {
                problems.push(J::Str(format!(
                    "companies[{i}]: {part} is missing or wrong"
                )));
                continue;
            }
        };
        if !names.insert(careerbrew_tutor::casefold(&row.name)) {
            problems.push(J::Str(format!(
                "companies: {} is listed twice",
                cut(&row.name, 600, terms)
            )));
            continue;
        }
        counts[row.status] += 1;
        match row.status {
            0 | 1 => ranked.push(row),
            2 => ask.push(row),
            _ => excluded.push(row),
        }
    }
    ranked.sort_by_key(|r| {
        (
            r.missing_pay,
            r.missing_post,
            -r.score,
            -r.pay,
            -r.ai,
            r.name.to_lowercase(),
        )
    });
    ask.sort_by_key(|r| (r.ask_by.unwrap_or(i64::MAX), r.name.to_lowercase()));
    excluded.sort_by_key(|r| r.name.to_lowercase());
    let has_ranked = !ranked.is_empty();
    let ranked = ranked
        .into_iter()
        .enumerate()
        .map(|(i, mut r)| {
            r.row.push(("rank".into(), J::Int((i + 1) as i64)));
            J::Map(r.row)
        })
        .collect();
    let mut overdue = 0;
    let ask = ask
        .into_iter()
        .map(|mut r| {
            let late = r.ask_by.is_some_and(|by| by < today);
            overdue += usize::from(late);
            r.row.push(("overdue".into(), J::Bool(late)));
            J::Map(r.row)
        })
        .collect();
    let excluded = excluded.into_iter().map(|r| J::Map(r.row)).collect();
    let limit = search::settings(source)?.hours_per_week;
    let weeks = weeks(study, today, limit, &mut plan_problems, terms)?;
    let (phases, measures) =
        phases_and_measures(study, &mut plan_problems, terms, check_measurement)?;
    let (questions, resources) =
        questions_and_resources(study, today, &mut overdue, &mut plan_problems, terms)?;
    let coverage = coverage(study, &weeks, &mut plan_problems);
    let broken_weeks = plan_problems
        .iter()
        .any(|p| matches!(p, J::Str(p) if p.starts_with("weeks[")));
    let rules = learning_rules(study, &weeks, &mut plan_problems, terms);
    let age = today - day_number(checked)?;
    let starts = weeks.first().map(|w| w.start);
    let ended = weeks
        .last()
        .map(|w| w.start + 7)
        .filter(|&end| end <= today);
    let before_start = shown(study, "before_start", terms);
    let json = J::map(vec![
        ("date", J::str(checked)),
        ("days_old", J::Int(age)),
        (
            "file",
            J::Str(format!("out/reports/job-switch-{label}.json")),
        ),
        ("rule", J::str(RULE)),
        ("ranked", J::List(ranked)),
        ("ask", J::List(ask)),
        ("excluded", J::List(excluded)),
        (
            "counts",
            J::map(
                CANADA
                    .into_iter()
                    .zip(counts.into_iter().map(J::Int))
                    .collect(),
            ),
        ),
        ("weeks", J::List(weeks.iter().map(Week::json).collect())),
        (
            "this_week",
            weeks
                .iter()
                .find(|w| w.current)
                .map_or(J::Null, |w| J::Int(w.number)),
        ),
        ("starts", date(starts)),
        ("phases", J::List(phases)),
        ("measures", J::List(measures)),
        ("before_start", J::str(&before_start)),
        ("ended", date(ended)),
        ("open_questions", J::List(questions)),
        ("resources", J::List(resources)),
        ("loop_coverage", J::List(coverage)),
        ("learning_rules", J::List(rules)),
        ("problems", J::List(problems)),
        ("plan_problems", J::List(plan_problems)),
    ]);
    Some(Some(Switch {
        json,
        weeks,
        before_start,
        ranked: has_ranked,
        broken_weeks,
        age,
        overdue,
    }))
}

impl Switch {
    /// The empty view of a newest file that is not read. `label` is None when
    /// every file name holds a day that is not real.
    fn unread(label: Option<&str>, today: i64, problems: Vec<J>) -> Self {
        let age = label.and_then(day_number).map(|day| today - day);
        let empty = || J::List(Vec::new());
        let file = label.map_or("out/reports".to_owned(), |label| {
            format!("out/reports/job-switch-{label}.json")
        });
        let json = J::map(vec![
            ("date", label.map_or(J::Null, J::str)),
            ("days_old", age.map_or(J::Null, J::Int)),
            ("file", J::Str(file)),
            ("rule", J::str("")),
            ("ranked", empty()),
            ("ask", empty()),
            ("excluded", empty()),
            (
                "counts",
                J::map(CANADA.into_iter().map(|label| (label, J::Int(0))).collect()),
            ),
            ("weeks", empty()),
            ("this_week", J::Null),
            ("starts", J::Null),
            ("phases", empty()),
            ("measures", empty()),
            ("before_start", J::str("")),
            ("ended", J::Null),
            ("open_questions", empty()),
            ("resources", empty()),
            ("loop_coverage", empty()),
            ("learning_rules", empty()),
            ("problems", J::List(problems.clone())),
            ("plan_problems", J::List(problems)),
        ]);
        Self {
            json,
            weeks: Vec::new(),
            before_start: String::new(),
            ranked: false,
            broken_weeks: false,
            age: age.unwrap_or(0),
            overdue: 0,
        }
    }
}

/// A positive integer that `i64` does not hold.
fn past_i64(digits: &str) -> bool {
    !digits.starts_with('-') && digits.parse::<i64>().is_err()
}

fn weeks(
    study: &Canon,
    today: i64,
    limit: f64,
    problems: &mut Vec<J>,
    terms: &[String],
) -> Option<Vec<Week>> {
    let mut weeks = Vec::new();
    let mut numbers = BTreeSet::new();
    for (i, raw) in rows(study, "weeks").iter().enumerate() {
        let Some(week) = Week::read(raw, today, terms)? else {
            problems.push(J::Str(format!(
                "weeks[{i}]: week or date is missing or wrong"
            )));
            continue;
        };
        if !numbers.insert(week.number) {
            problems.push(J::Str(format!(
                "weeks[{i}]: week {} is listed twice",
                week.number
            )));
            continue;
        }
        match &week.hours {
            None => {
                let what = match field(raw, "hours") {
                    None | Some(Canon::Null) => "missing",
                    Some(Canon::Int(n)) if past_i64(&n.to_string()) => "too large a number",
                    Some(_) => "not a number of hours above 0",
                };
                problems.push(J::Str(format!("weeks[{i}].hours: {what}")));
            }
            Some(hours) if hours.num() > limit => problems.push(J::Str(format!(
                "week {}: {} h is over your limit of {} h a week",
                week.number,
                fmt_g_any(hours.num())?,
                fmt_g_any(limit)?
            ))),
            Some(_) => {}
        }
        weeks.push(week);
    }
    weeks.sort_by_key(|w| w.start);
    Some(weeks)
}

fn phases_and_measures(
    study: &Canon,
    problems: &mut Vec<J>,
    terms: &[String],
    check_measurement: impl Fn(&str) -> Option<Option<&'static str>>,
) -> Option<(Vec<J>, Vec<J>)> {
    let mut phases = Vec::new();
    for (i, entry) in rows(study, "phases").iter().enumerate() {
        if matches!(entry, Canon::Map(_)) {
            phases.push(J::map(texts(
                entry,
                &["weeks", "dates", "stage", "do", "check"],
                terms,
            )));
        } else {
            problems.push(J::Str(format!("phases[{i}]: not a phase")));
        }
    }
    let mut measures = Vec::new();
    for (i, entry) in rows(study, "measures").iter().enumerate() {
        if !matches!(entry, Canon::Map(_)) {
            problems.push(J::Str(format!("measures[{i}]: not a measure")));
            continue;
        }
        let fields = ["metric", "baseline", "target", "pivot", "command"];
        let row = texts(entry, &fields, terms);
        let missing = row
            .iter()
            .filter_map(|(key, value)| match value {
                J::Str(value) if value.is_empty() => Some(*key),
                _ => None,
            })
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            problems.push(J::Str(format!(
                "measures[{i}]: {} missing",
                missing.join(", ")
            )));
        }
        let pivot = text(entry, "pivot");
        if !pivot.is_empty() && !pivot.chars().any(|c| c.is_numeric()) {
            problems.push(J::Str(format!("measures[{i}]: the pivot has no number")));
        }
        let command = text(entry, "command");
        if !command.is_empty() {
            if let Some(problem) = check_measurement(&command)? {
                problems.push(J::Str(format!("measures[{i}]: {problem}")));
            }
        }
        measures.push(J::map(row));
    }
    Some((phases, measures))
}

fn questions_and_resources(
    study: &Canon,
    today: i64,
    overdue: &mut usize,
    problems: &mut Vec<J>,
    terms: &[String],
) -> Option<(Vec<J>, Vec<J>)> {
    let mut questions = Vec::new();
    for (i, entry) in rows(study, "open_questions").iter().enumerate() {
        let question = text(entry, "question");
        if question.is_empty() {
            problems.push(J::Str(format!("open_questions[{i}]: question is missing")));
            continue;
        }
        let by = saved_day(entry, "by")?;
        let late = by.is_some_and(|by| by < today);
        *overdue += usize::from(late);
        questions.push(J::map(vec![
            ("question", J::Str(cut(&question, 600, terms))),
            ("next", J::Str(shown(entry, "next", terms))),
            ("by", date(by)),
            ("overdue", J::Bool(late)),
        ]));
    }
    let mut resources = Vec::new();
    for (i, entry) in rows(study, "resources").iter().enumerate() {
        if text(entry, "gap").is_empty() || text(entry, "resource").is_empty() {
            problems.push(J::Str(format!(
                "resources[{i}]: gap or resource is missing"
            )));
            continue;
        }
        let mut row = texts(entry, &["gap", "resource", "cost", "hours"], terms);
        let proof = link(entry, "link");
        if matches!(proof, J::Null) {
            problems.push(J::Str(format!(
                "resources[{i}]: link is missing or not an https link"
            )));
        }
        row.push(("link", proof));
        row.push(("checked", date(saved_day(entry, "checked")?)));
        resources.push(J::map(row));
    }
    Some((questions, resources))
}

fn coverage(study: &Canon, weeks: &[Week], problems: &mut Vec<J>) -> Vec<J> {
    let Some(coverage @ Canon::Map(_)) = field(study, "loop_coverage") else {
        if !weeks.is_empty() {
            problems.push(J::str("loop_coverage: missing; say which weeks drill system design, behavioral and technical deep dive"));
        }
        return Vec::new();
    };
    let mut result = Vec::new();
    for (part, name) in LOOP {
        let raw = rows(coverage, part);
        for (j, item) in raw.iter().enumerate() {
            if !matches!(item, Canon::Int(_)) {
                problems.push(J::Str(format!(
                    "loop_coverage.{part}: entry {j} is not a whole week number"
                )));
            }
        }
        if raw.is_empty() {
            problems.push(J::Str(format!("loop_coverage: no week drills {name}")));
        }
        let mut covered = BTreeSet::new();
        for item in raw {
            let Canon::Int(number) = item else {
                continue;
            };
            let number = number.to_string();
            match weeks.iter().find(|week| week.number.to_string() == number) {
                Some(week) => {
                    covered.insert(week.number);
                }
                None => problems.push(J::Str(format!(
                    "loop_coverage.{part}: week {number} is not in the plan"
                ))),
            }
        }
        result.push(J::map(vec![
            ("part", J::str(part)),
            ("name", J::str(name)),
            ("weeks", J::List(covered.into_iter().map(J::Int).collect())),
        ]));
    }
    result
}

fn learning_rules(
    study: &Canon,
    weeks: &[Week],
    problems: &mut Vec<J>,
    terms: &[String],
) -> Vec<J> {
    let rows = rows(study, "learning_rules");
    if rows.is_empty() && !weeks.is_empty() {
        problems.push(J::str(
            "learning_rules: missing; cite the learning rule each practice follows",
        ));
    }
    let mut rules = Vec::new();
    for (i, entry) in rows.iter().enumerate() {
        let rule = text(entry, "rule");
        if rule.is_empty() {
            problems.push(J::Str(format!("learning_rules[{i}]: rule is missing")));
            continue;
        }
        let source = link(entry, "source");
        if matches!(source, J::Null) {
            problems.push(J::Str(format!(
                "learning_rules[{i}]: source is missing or not an https link"
            )));
        }
        rules.push(J::map(vec![
            ("rule", J::Str(cut(&rule, 600, terms))),
            ("cite", J::Str(shown(entry, "cite", terms))),
            ("source", source),
        ]));
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::cell;

    #[test]
    fn the_fifteenth_word_cannot_split_a_phrase() {
        let text = format!("{}Zorblatt sample", "word ".repeat(14));
        let shown = cell(&text, &["Zorblatt sample".into()]);
        assert!(shown.ends_with(" …") && !shown.contains("Zorb"));
    }

    /// `test_short_cell_preserves_mixed_whitespace`: a short cell is not rejoined.
    #[test]
    fn a_short_cell_keeps_its_tabs_and_double_spaces() {
        let text = "one\ttwo  three four five six seven eight nine ten";
        assert_eq!(cell(text, &[]), text);
    }
}
