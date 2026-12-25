//! Saved job-switch shortlists and study plans for the command center.

use super::{action, civil, day_number, fmt_g, get, Io, J};
use crate::search;
use crate::stored::py_round;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::json_yaml;
use chrono::{NaiveDate, Weekday};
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
/// Python reads no more than this many characters of a file.
const FILE_MAX: usize = 2_000_000;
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
        Some(Canon::Float(n)) => format!("{n:?}"),
        _ => return String::new(),
    };
    field
        .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(600)
        .collect()
}

fn as_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else { return None };
    n.to_string().parse().ok()
}

/// `date.fromisoformat(text[:10])`: the dashed, compact and week forms.
fn py_date(text: &str) -> Option<i64> {
    let head: String = text.chars().take(10).collect();
    let shape: String = head
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    let digits: String = head.chars().filter(char::is_ascii_digit).collect();
    let part = |range: std::ops::Range<usize>| digits.get(range)?.parse::<u32>().ok();
    let year = i32::try_from(part(0..4)?).ok().filter(|&y| y > 0)?;
    let day = match shape.as_str() {
        "0000-00-00" | "00000000" => NaiveDate::from_ymd_opt(year, part(4..6)?, part(6..8)?)?,
        "0000-W00-0" | "0000W000" | "0000-W00" | "0000W00" => {
            let weekday =
                Weekday::try_from(u8::try_from(part(6..7).unwrap_or(1)).ok()?.checked_sub(1)?);
            NaiveDate::from_isoywd_opt(year, part(4..6)?, weekday.ok()?)?
        }
        _ => return None,
    };
    day_number(&day.format("%Y-%m-%d").to_string())
}

/// `_day(value.get(key))`: `str()` of a number can be a compact date.
fn as_day(value: &Canon, key: &str) -> Option<i64> {
    match field(value, key)? {
        Canon::Str(date) => py_date(date),
        Canon::Int(n) => py_date(&n.to_string()),
        _ => None,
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

fn texts<'a>(value: &Canon, keys: &'a [&'a str]) -> Vec<(&'a str, J)> {
    keys.iter()
        .map(|&key| (key, J::Str(text(value, key))))
        .collect()
}

fn cell(text: &str) -> String {
    let mut words = text.split_whitespace();
    let prefix = words.by_ref().take(15).collect::<Vec<_>>();
    if words.next().is_none() {
        text.to_owned()
    } else {
        format!("{} …", prefix.join(" "))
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

/// `_company`: a wrong row is named and left out.
fn company(raw: &Canon, at: usize, problems: &mut Vec<J>) -> Option<Company> {
    let name = text(raw, "company");
    let fit = field(raw, "fit").and_then(|fit| {
        let mut scores = [0; FIT.len()];
        for (score, key) in scores.iter_mut().zip(FIT) {
            *score = field(fit, key)
                .and_then(as_int)
                .filter(|n| (0..=2).contains(n))?;
        }
        Some(scores)
    });
    let canada = match field(raw, "canada") {
        Some(Canon::Str(canada)) => CANADA.iter().position(|label| label == canada),
        _ => None,
    };
    let (Some(mut score_by), Some(status), false) = (fit, canada, name.is_empty()) else {
        let bad = if name.is_empty() {
            "company"
        } else if fit.is_none() {
            "fit"
        } else {
            "canada"
        };
        problems.push(J::Str(format!(
            "companies[{at}]: {bad} is missing or wrong"
        )));
        return None;
    };
    let canada = CANADA[status];
    let pay_known = matches!(field(raw, "pay_known"), Some(Canon::Bool(true)));
    if !pay_known {
        score_by[0] = 0;
    }
    let score = score_by.iter().sum();
    let mut row = vec![
        ("company", J::str(&name)),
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
    row.extend(texts(raw, &COMPANY_TEXT));
    let proof = link(raw, "canada_url");
    if status < 2 && matches!(proof, J::Null) {
        problems.push(J::Str(format!(
            "companies[{at}]: canada_url is missing or not an https link"
        )));
    }
    row.push(("canada_url", proof));
    row.push(("loop_source", link(raw, "loop_source")));
    let ask_by = as_day(raw, "ask_by");
    for key in ["post_date", "ask_by", "checked"] {
        row.push((key, date(as_day(raw, key))));
    }
    let mut missing_post = false;
    let mut missing_pay = false;
    if let Some(misses) = field(raw, "misses") {
        let known = |miss: &Canon| matches!(miss, Canon::Str(key) if key == "post" || key == "pay");
        match misses {
            Canon::List(misses) if misses.iter().all(known) => {
                for miss in misses {
                    missing_post |= matches!(miss, Canon::Str(key) if key == "post");
                    missing_pay |= matches!(miss, Canon::Str(key) if key == "pay");
                }
            }
            _ => problems.push(J::Str(format!("companies[{at}]: misses is wrong"))),
        }
    }
    let misses = [("post", missing_post), ("pay", missing_pay)]
        .into_iter()
        .filter(|(_, missing)| *missing)
        .map(|(name, _)| J::str(name))
        .collect();
    row.push(("misses", J::List(misses)));
    row.push((
        "where_remote_cell",
        J::Str(cell(&text(raw, "where_remote"))),
    ));
    row.push(("when_cell", J::Str(cell(&text(raw, "when")))));
    Some(Company {
        row: row.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        name,
        status,
        ask_by,
        missing_pay,
        missing_post,
        score,
        pay: score_by[0],
        ai: score_by[1],
    })
}

struct Week {
    number: i64,
    start: i64,
    stage: String,
    main: String,
    side: String,
    check: String,
    hours: J,
    current: bool,
}

impl Week {
    /// `_week`: none without a start day and a whole week number. Hours that
    /// are not a finite number above 0 are `null`.
    fn read(raw: &Canon, today: i64) -> Option<Self> {
        let start = as_day(raw, "date")?;
        let hours = match field(raw, "hours") {
            Some(Canon::Int(n)) => n.to_string().parse().ok().map(J::Int),
            Some(Canon::Float(n)) if n.is_finite() => Some(J::Float(*n)),
            _ => None,
        };
        Some(Self {
            number: as_int(field(raw, "week")?)?,
            start,
            stage: text(raw, "stage"),
            main: text(raw, "main"),
            side: text(raw, "side"),
            check: text(raw, "check"),
            hours: hours.filter(|hours| hours.num() > 0.0).unwrap_or(J::Null),
            current: (start..start + 7).contains(&today),
        })
    }

    fn planned(&self) -> Option<f64> {
        match self.hours {
            J::Null => None,
            _ => Some(self.hours.num()),
        }
    }

    fn json(&self) -> J {
        J::map(vec![
            ("week", J::Int(self.number)),
            ("date", date(Some(self.start))),
            ("stage", J::str(&self.stage)),
            ("main", J::str(&self.main)),
            ("side", J::str(&self.side)),
            ("check", J::str(&self.check)),
            ("hours", self.hours.clone()),
            ("now", J::Bool(self.current)),
        ])
    }
}

/// Text that Python's reader may accept when this one does not: a lone
/// surrogate, or nesting deeper than this reader follows.
fn only_python_judges(text: &str) -> bool {
    text.contains("\\ud") || text.contains("\\uD") || text.matches(['[', '{']).count() > 100
}

/// `_load`: the version 1 object of one file, `Some(None)` when it holds none.
/// `None` for a file that cannot be read, or that only Python can judge.
fn read_file(source: &Io, path: &Path) -> Option<Option<Canon>> {
    let Some(text) = source.store().read_text(path, None, true).ok()? else {
        return Some(None);
    };
    let text: String = text.chars().take(FILE_MAX).collect();
    let Ok(value) = json_yaml::json_read(&text) else {
        return (!only_python_judges(&text)).then_some(None);
    };
    let first = match field(&value, "version") {
        Some(Canon::Int(n)) => n.to_string() == "1",
        Some(Canon::Float(n)) => *n == 1.0,
        Some(Canon::Bool(yes)) => *yes,
        _ => false,
    };
    Some(first.then_some(value))
}

/// An in-memory view of the file and the plan values needed by the other blocks.
pub(super) struct Switch {
    pub json: J,
    weeks: Vec<Week>,
    /// A week row was wrong, so the weeks do not add up to one target.
    broken: bool,
    before_start: String,
    pub ranked: bool,
    age: i64,
    overdue: usize,
}

impl Switch {
    pub fn plan_end(&self) -> Option<i64> {
        self.weeks.last().map(|week| week.start + 6)
    }

    pub fn target(&self, today: i64) -> Option<search::Plan> {
        let first = self.weeks.first()?;
        let planned: Option<Vec<f64>> = self.weeks.iter().map(Week::planned).collect();
        let hours = planned.filter(|_| !self.broken)?.iter().sum();
        let pace = self
            .weeks
            .iter()
            .rfind(|w| w.start <= today)
            .unwrap_or(first);
        Some(search::Plan {
            from: first.start,
            weeks: self.weeks.len() as f64,
            hours: py_round(hours, 1),
            pace: pace.planned()?,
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
            if let Some(hours) = week.planned() {
                why.push(format!("{} h planned", fmt_g(hours)?));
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

impl Switch {
    /// The empty view of a newest file that cannot be used, with why.
    fn unread(label: Option<&str>, today: i64, problems: Vec<J>) -> Self {
        let age = label.and_then(py_date).map(|day| today - day);
        let file = label.map_or_else(
            || "out/reports".to_owned(),
            |label| format!("out/reports/job-switch-{label}.json"),
        );
        let empty = |key| (key, J::List(Vec::new()));
        let json = J::map(vec![
            ("date", label.map_or(J::Null, J::str)),
            ("days_old", age.map_or(J::Null, J::Int)),
            ("file", J::Str(file)),
            ("rule", J::str("")),
            empty("ranked"),
            empty("ask"),
            empty("excluded"),
            (
                "counts",
                J::map(CANADA.map(|label| (label, J::Int(0))).to_vec()),
            ),
            empty("weeks"),
            ("this_week", J::Null),
            ("starts", J::Null),
            empty("phases"),
            empty("measures"),
            ("before_start", J::str("")),
            ("ended", J::Null),
            empty("open_questions"),
            empty("resources"),
            empty("loop_coverage"),
            empty("learning_rules"),
            ("problems", J::List(problems)),
            empty("plan_problems"),
        ]);
        Self {
            json,
            weeks: Vec::new(),
            broken: false,
            before_start: String::new(),
            ranked: false,
            age: age.unwrap_or(0),
            overdue: 0,
        }
    }
}

pub(super) fn read(
    source: &Io,
    today: i64,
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
    files.retain(|(label, _)| match py_date(label) {
        Some(_) => true,
        None => {
            problems.push(J::Str(format!("job-switch-{label}.json: the date in its name is not a real day, so it is not read")));
            false
        }
    });
    let Some((label, newest)) = files.pop() else {
        return Some((!problems.is_empty()).then(|| Switch::unread(None, today, problems)));
    };
    let Some(recent) = read_file(source, &newest)? else {
        problems.push(J::str("the file is not a version 1 job-switch object"));
        return Some(Some(Switch::unread(Some(&label), today, problems)));
    };
    let mut plan_problems = Vec::new();
    let borrow = |marker, problems: &mut Vec<J>, kind| {
        if !rows(&recent, marker).is_empty() {
            return Some(None);
        }
        for (day, path) in files.iter().rev() {
            let Some(old) = read_file(source, path)? else {
                continue;
            };
            if !rows(&old, marker).is_empty() {
                let name = format!("job-switch-{day}.json");
                problems.push(J::Str(match kind {
                    "companies" => format!("it has no companies, so they come from {name}: copy them into this file"),
                    _ => format!("it has no study plan, so the plan comes from {name}: copy that plan into this file"),
                }));
                return Some(Some(old));
            }
        }
        Some(None)
    };
    let earlier_companies = borrow("companies", &mut problems, "companies")?;
    let earlier_plan = borrow("weeks", &mut plan_problems, "plan")?;
    let shortlist = earlier_companies.as_ref().unwrap_or(&recent);
    let study = earlier_plan.as_ref().unwrap_or(&recent);
    let mut counts = [0_i64; CANADA.len()];
    let mut names = BTreeSet::new();
    let mut ranked = Vec::new();
    let mut ask = Vec::new();
    let mut excluded = Vec::new();
    for (at, row) in rows(shortlist, "companies").iter().enumerate() {
        let Some(row) = company(row, at, &mut problems) else {
            continue;
        };
        if !names.insert(careerbrew_tutor::casefold(&row.name)) {
            problems.push(J::Str(format!("companies: {} is listed twice", row.name)));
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
    let weeks = weeks(study, today, limit, &mut plan_problems)?;
    let (phases, measures) = phases_and_measures(study, &mut plan_problems, check_measurement)?;
    let (questions, resources) =
        questions_and_resources(study, today, &mut overdue, &mut plan_problems);
    let coverage = coverage(study, &weeks, &mut plan_problems);
    let rules = learning_rules(study, &weeks, &mut plan_problems);
    let age = today - day_number(&label)?;
    let starts = weeks.first().map(|w| w.start);
    let ended = weeks
        .last()
        .map(|w| w.start + 7)
        .filter(|&end| end <= today);
    let before_start = text(study, "before_start");
    let broken = plan_problems
        .iter()
        .any(|problem| matches!(problem, J::Str(text) if text.starts_with("weeks[")));
    let json = J::map(vec![
        ("date", J::str(&label)),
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
        broken,
        before_start,
        ranked: has_ranked,
        age,
        overdue,
    }))
}

fn weeks(study: &Canon, today: i64, limit: f64, problems: &mut Vec<J>) -> Option<Vec<Week>> {
    let mut weeks = Vec::new();
    let mut numbers = BTreeSet::new();
    for (at, raw) in rows(study, "weeks").iter().enumerate() {
        let Some(week) = Week::read(raw, today) else {
            problems.push(J::Str(format!(
                "weeks[{at}]: week or date is missing or wrong"
            )));
            continue;
        };
        if !numbers.insert(week.number) {
            problems.push(J::Str(format!(
                "weeks[{at}]: week {} is listed twice",
                week.number
            )));
            continue;
        }
        match week.planned() {
            None => {
                let why = match field(raw, "hours") {
                    None | Some(Canon::Null) => "missing",
                    Some(_) => "not a number of hours above 0",
                };
                problems.push(J::Str(format!("weeks[{at}].hours: {why}")));
            }
            Some(hours) if hours > limit => problems.push(J::Str(format!(
                "week {}: {} h is over your limit of {} h a week",
                week.number,
                fmt_g(hours)?,
                fmt_g(limit)?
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
    check_measurement: impl Fn(&str) -> Option<Option<&'static str>>,
) -> Option<(Vec<J>, Vec<J>)> {
    let mut phases = Vec::new();
    for (i, entry) in rows(study, "phases").iter().enumerate() {
        if matches!(entry, Canon::Map(_)) {
            phases.push(J::map(texts(
                entry,
                &["weeks", "dates", "stage", "do", "check"],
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
        let row = texts(entry, &fields);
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
) -> (Vec<J>, Vec<J>) {
    let mut questions = Vec::new();
    for (i, entry) in rows(study, "open_questions").iter().enumerate() {
        let question = text(entry, "question");
        if question.is_empty() {
            problems.push(J::Str(format!("open_questions[{i}]: question is missing")));
            continue;
        }
        let by = as_day(entry, "by");
        let late = by.is_some_and(|by| by < today);
        *overdue += usize::from(late);
        questions.push(J::map(vec![
            ("question", J::Str(question)),
            ("next", J::Str(text(entry, "next"))),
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
        let mut row = texts(entry, &["gap", "resource", "cost", "hours"]);
        row.push(("link", link(entry, "link")));
        resources.push(J::map(row));
    }
    (questions, resources)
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
        for (at, item) in raw.iter().enumerate() {
            if !matches!(item, Canon::Int(_)) {
                problems.push(J::Str(format!(
                    "loop_coverage.{part}: entry {at} is not a whole week number"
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
            match as_int(item).filter(|n| weeks.iter().any(|week| week.number == *n)) {
                Some(known) => {
                    covered.insert(known);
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

fn learning_rules(study: &Canon, weeks: &[Week], problems: &mut Vec<J>) -> Vec<J> {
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
            ("rule", J::Str(rule)),
            ("cite", J::Str(text(entry, "cite"))),
            ("source", source),
        ]));
    }
    rules
}
