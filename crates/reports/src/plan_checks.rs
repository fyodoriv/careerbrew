//! Checks a saved job-switch plan before the skill keeps it (issue 1331): practice gaps, lines that send the person
//! to their employer, and words that give away a job search in text meant for use at work.
//! The patterns and words are `config/plan-checks.yaml` and `config/work-safe-words.yaml`.
//! `regex` has no look-around, so the words around a match are checked here.

use careerbrew_setup::redaction::py_space;
use chrono::{Datelike, Duration, NaiveDate};
use regex::{Captures, Regex};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

/// Plan weeks in a row with no behavioral drill before it is a problem.
const MAX_QUIET_WEEKS: usize = 4;
const TEXT_MAX: usize = 600;
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

struct Rules {
    date: Regex,
    lesson_command: Regex,
    help_flag: Regex,
    top_pick: Regex,
    practice: Regex,
    booking: Regex,
    drill_start: Regex,
    employer_ask: Regex,
    employer_topic: Regex,
    negation: Regex,
}

fn config(text: &str) -> Value {
    let canon =
        careerbrew_vault::json_yaml::yaml_read(text).expect("a tracked config file is valid YAML");
    careerbrew_setup::value::from_canon(&canon)
}

pub(crate) fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a tracked pattern compiles")
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        let raw = config(include_str!("../../../config/plan-checks.yaml"));
        let date = raw["date"].as_str().expect("the date pattern");
        let get = |name: &str| {
            let text = raw[name].as_str().expect("a named pattern");
            pattern(&format!("(?i){}", text.replace("DATE", date)))
        };
        Rules {
            date: get("date"),
            lesson_command: get("lesson_command"),
            help_flag: get("help_flag"),
            top_pick: get("top_pick"),
            practice: get("practice"),
            booking: get("booking"),
            drill_start: get("drill_start"),
            employer_ask: get("employer_ask"),
            employer_topic: get("employer_topic"),
            negation: get("negation"),
        }
    })
}

/// Whether any match, at any start, passes `accept`.
fn any_match(regex: &Regex, text: &str, accept: impl Fn(&Captures<'_>) -> bool) -> bool {
    let mut at = 0;
    while at <= text.len() {
        let Some(found) = regex.captures_at(text, at) else {
            break;
        };
        if accept(&found) {
            return true;
        }
        let start = found.get(0).map_or(at, |m| m.start());
        at = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Whether the words the `middle` group matched include `word`.
fn middle_has(found: &Captures<'_>, word: &str) -> bool {
    found.name("middle").is_some_and(|middle| {
        middle
            .as_str()
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|part| part.eq_ignore_ascii_case(word))
    })
}

fn starts_a_lesson(text: &str) -> bool {
    let rules = rules();
    any_match(&rules.lesson_command, text, |found| {
        let whole = found.get(0).expect("a match");
        let part_of_word = |c: char| c.is_alphanumeric() || c == '_' || c == '/';
        if found.name("slash").is_some()
            && (text[..whole.start()]
                .chars()
                .next_back()
                .is_some_and(|c| part_of_word(c) || c == '.')
                || text[whole.end()..]
                    .chars()
                    .next()
                    .is_some_and(|c| part_of_word(c) || c == '-'))
        {
            return false;
        }
        // A help flag in the same command only prints help.
        let tail = &text[whole.end()..];
        let end = tail
            .char_indices()
            .find(|&(i, c)| {
                matches!(c, '`' | '\n' | ';')
                    || (c == '.' && tail[i + 1..].starts_with(char::is_whitespace))
            })
            .map_or(tail.len(), |(i, _)| i);
        !rules.help_flag.find(tail).is_some_and(|m| m.start() <= end)
    })
}

fn practises(text: &str) -> bool {
    let rules = rules();
    let left = rules.booking.replace_all(text, "");
    any_match(&rules.practice, &left, |found| !middle_has(found, "the"))
}

fn asks_the_employer(sentence: &str) -> bool {
    let rules = rules();
    // "resume" the verb is work talk, not the document.
    let topic = words()
        .allowed_patterns
        .iter()
        .fold(sentence.to_owned(), |text, verb| {
            verb.replace_all(&text, " | ").into_owned()
        });
    rules.employer_topic.is_match(&topic)
        && any_match(&rules.employer_ask, sentence, |found| {
            let start = found.get(0).expect("a match").start();
            !middle_has(found, "hiring") && !rules.negation.is_match(&sentence[..start])
        })
}

fn sentences(text: &str) -> Vec<&str> {
    static BREAK: OnceLock<Regex> = OnceLock::new();
    let mut out = Vec::new();
    let mut start = 0;
    for found in BREAK
        .get_or_init(|| pattern(r"[.!?;]\s+|\n"))
        .find_iter(text)
    {
        // The punctuation stays with its sentence.
        let keep = usize::from(!found.as_str().starts_with('\n'));
        out.push(&text[start..found.start() + keep]);
        start = found.end();
    }
    out.push(&text[start..]);
    out
}

fn refusal(place: &str) -> String {
    format!("{place}: asks the person to go to their employer; use their own records, or leave the claim out")
}

/// The plan's own field names. Any other key is supplied text, so a refusal names it by position.
const FIELDS: &str = "version companies weeks phases measures open_questions resources loop_coverage learning_rules \
before_start company fit pay ai dev world remote canada pay_known role fit_note where_remote canada_url canada_label \
canada_note evidence post_date ask_by checked when rounds judge prep story next stage loop_source loop_source_kind \
misses week date main side check hours dates do metric baseline target pivot command question by gap resource cost \
link system_design behavioral deep_dive rule cite source";

fn walk(part: &Value, place: &str) -> Result<(), String> {
    match part {
        // One form for accented letters, so that a combining accent reads as the letter it makes.
        Value::String(text) if sentences(&nfc(text)).into_iter().any(asks_the_employer) => {
            Err(refusal(place))
        }
        Value::Object(items) => items.iter().enumerate().try_for_each(|(i, (key, value))| {
            let name = if FIELDS.split_whitespace().any(|field| field == key) {
                key.clone()
            } else {
                format!("#{}", i + 1)
            };
            walk(value, &format!("{place}.{name}"))
        }),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .try_for_each(|(i, value)| walk(value, &format!("{place}.{i}"))),
        _ => Ok(()),
    }
}

/// A safety net, not the judge: refuses the clearest lines that send the person to their employer about a résumé,
/// CV, job search or interview. `input` is a JSON plan or a plain text. The reason names the place, not the text.
pub fn employer(input: &str) -> Result<(), String> {
    match serde_json::from_str::<Value>(input) {
        Ok(plan @ (Value::Object(_) | Value::Array(_))) => walk(&plan, "plan"),
        _ => input.lines().enumerate().try_for_each(|(i, line)| {
            walk(&Value::String(line.into()), &format!("text.line.{}", i + 1))
        }),
    }
}

fn nfc(text: &str) -> String {
    text.nfc().collect()
}

/// A word or phrase: a space, a hyphen and an underscore read the same.
fn phrase(words: &str) -> Regex {
    let parts: Vec<String> = nfc(words)
        .split(|c: char| py_space(c) || c == '_' || c == '-')
        .map(regex::escape)
        .collect();
    pattern(&format!(r"(?i){}", parts.join(r"[\s_-]+")))
}

/// The next whole-word match at or after `at`, a plural included.
fn whole_word(regex: &Regex, text: &str, mut at: usize) -> Option<(usize, usize)> {
    let free = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    while at <= text.len() {
        let found = regex.find_at(text, at)?;
        if free(text[..found.start()].chars().next_back()) {
            let rest = &text[found.end()..];
            for suffix in ["s", "es", ""] {
                let head = rest.get(..suffix.len());
                if head.is_some_and(|h| h.eq_ignore_ascii_case(suffix))
                    && free(rest[suffix.len()..].chars().next())
                {
                    return Some((found.start(), found.end() + suffix.len()));
                }
            }
        }
        at = found.start()
            + text[found.start()..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
    }
    None
}

struct WorkWords {
    blocked: Vec<(String, Regex)>,
    allowed: Vec<Regex>,
    allowed_patterns: Vec<Regex>,
}

fn words() -> &'static WorkWords {
    static WORDS: OnceLock<WorkWords> = OnceLock::new();
    WORDS.get_or_init(|| {
        let raw = config(include_str!("../../../config/work-safe-words.yaml"));
        let list = |name: &str| -> Vec<String> {
            raw[name]
                .as_array()
                .expect("a list")
                .iter()
                .map(|item| item.as_str().expect("a word").to_owned())
                .collect()
        };
        WorkWords {
            blocked: list("blocked")
                .into_iter()
                .map(|word| {
                    let regex = phrase(&word);
                    (word, regex)
                })
                .collect(),
            allowed: list("allowed").iter().map(|word| phrase(word)).collect(),
            allowed_patterns: list("allowed_patterns")
                .iter()
                .map(|text| pattern(&format!("(?im){text}")))
                .collect(),
        }
    })
}

/// The words in a text meant for use at work that give away a job search, in list order.
pub fn work_words(text: &str) -> Vec<&'static str> {
    let words = words();
    let mut left = nfc(text);
    // A mark replaces work talk, so the words around it never join into a phrase.
    for regex in &words.allowed {
        let mut out = String::new();
        let mut copied = 0;
        while let Some((start, end)) = whole_word(regex, &left, copied) {
            out.push_str(&left[copied..start]);
            out.push_str(" | ");
            copied = end;
        }
        out.push_str(&left[copied..]);
        left = out;
    }
    for regex in &words.allowed_patterns {
        left = regex.replace_all(&left, " | ").into_owned();
    }
    words
        .blocked
        .iter()
        .filter(|(_, regex)| whole_word(regex, &left, 0).is_some())
        .map(|(word, _)| word.as_str())
        .collect()
}

/// A plan field as the Command center reads it: one line, at most 600 characters.
pub(crate) fn field(value: Option<&Value>) -> String {
    let text = match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => return String::new(),
    };
    text.split(py_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(TEXT_MAX)
        .collect()
}

pub(crate) fn list<'a>(data: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    data.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub(crate) struct Week {
    pub(crate) number: i64,
    date: NaiveDate,
    pub(crate) stage: String,
    pub(crate) main: String,
    pub(crate) side: String,
    pub(crate) check: String,
}

fn study_weeks(data: &Map<String, Value>) -> Vec<Week> {
    let mut weeks: Vec<Week> = Vec::new();
    for row in list(data, "weeks") {
        let date = row["date"].as_str().and_then(|text| {
            NaiveDate::parse_from_str(&text.chars().take(10).collect::<String>(), "%Y-%m-%d").ok()
        });
        let (Some(date), Some(number)) = (date, row["week"].as_i64()) else {
            continue;
        };
        if weeks.iter().all(|week| week.number != number) {
            weeks.push(Week {
                number,
                date,
                stage: field(row.get("stage")),
                main: field(row.get("main")),
                side: field(row.get("side")),
                check: field(row.get("check")),
            });
        }
    }
    weeks.sort_by_key(|week| week.date);
    weeks
}

/// A week whose date the checks cannot read is left out of them, so it is named.
fn unread_dates(data: &Map<String, Value>) -> impl Iterator<Item = String> + '_ {
    list(data, "weeks")
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            row["date"].as_str().is_some_and(|text| {
                let head: String = text.chars().take(10).collect();
                NaiveDate::parse_from_str(&head, "%Y-%m-%d").is_err()
            })
        })
        .map(|(i, _)| format!("weeks[{i}].date: write it as YYYY-MM-DD, so that the schedule checks can read this week"))
}

fn spans(numbers: &[i64]) -> String {
    match numbers {
        [one] => one.to_string(),
        _ => format!("{} to {}", numbers[0], numbers[numbers.len() - 1]),
    }
}

fn quiet_behavioral(weeks: &[Week], data: &Map<String, Value>) -> Vec<String> {
    let drilled: Vec<i64> = data
        .get("loop_coverage")
        .and_then(|coverage| coverage["behavioral"].as_array())
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_i64)
                .filter(|n| weeks.iter().any(|week| week.number == *n))
                .collect()
        })
        .unwrap_or_default();
    // No behavioral week at all is already its own problem.
    if drilled.is_empty() {
        return Vec::new();
    }
    let numbers: Vec<i64> = weeks.iter().map(|week| week.number).collect();
    numbers
        .split(|n| drilled.contains(n))
        .filter(|run| run.len() > MAX_QUIET_WEEKS)
        .map(|run| format!("weeks {} have no behavioral drill; add one so that no more than {MAX_QUIET_WEEKS} weeks in a row go without it", spans(run)))
        .collect()
}

/// The first real day written in the text. A day with no year is the first one on or after two months before `start`.
fn written_day(text: &str, start: NaiveDate) -> Option<NaiveDate> {
    for found in rules().date.captures_iter(text) {
        if let Some(iso) = found.name("iso") {
            match NaiveDate::parse_from_str(iso.as_str(), "%Y-%m-%d") {
                Ok(day) => return Some(day),
                Err(_) => continue,
            }
        }
        let name = found.name("month").or_else(|| found.name("month2"))?;
        let head: String = name
            .as_str()
            .chars()
            .take(3)
            .collect::<String>()
            .to_lowercase();
        let Some(month) = MONTHS.iter().position(|m| *m == head) else {
            continue;
        };
        let day = found
            .name("day")
            .or_else(|| found.name("day2"))
            .and_then(|m| m.as_str().parse::<u32>().ok());
        let year = found
            .name("year")
            .or_else(|| found.name("year2"))
            .and_then(|m| m.as_str().parse::<i32>().ok());
        let years = match year {
            Some(year) => vec![year],
            None => vec![start.year() - 1, start.year(), start.year() + 1],
        };
        for candidate in years {
            let when = day.and_then(|d| NaiveDate::from_ymd_opt(candidate, month as u32 + 1, d));
            let Some(when) = when else {
                break;
            };
            if year.is_some() || when >= start - Duration::days(60) {
                return Some(when);
            }
        }
    }
    None
}

/// The day the last top-pick application goes out: from the top-pick companies' `when`, else the last week of the
/// Top pick phase. None when the file says only when it starts.
fn last_top_pick(weeks: &[Week], data: &Map<String, Value>) -> Option<NaiveDate> {
    let top = &rules().top_pick;
    let start = weeks[0].date;
    // As the Command center reads them: the first readable row of each name counts, then only an eligible one.
    let mut seen = HashSet::new();
    let dated = list(data, "companies")
        .iter()
        .filter(|row| {
            let name = field(row.get("company"));
            !name.is_empty()
                && matches!(
                    row["canada"].as_str(),
                    Some("yes" | "region" | "ask" | "no")
                )
                && ["pay", "ai", "dev", "world", "remote"]
                    .iter()
                    .all(|part| row["fit"][part].as_u64().is_some_and(|n| n <= 2))
                && seen.insert(careerbrew_tutor::casefold(&name))
        })
        .filter(|row| matches!(row["canada"].as_str(), Some("yes" | "region")))
        .filter_map(|row| {
            let when = field(row.get("when"));
            (top.is_match(&field(row.get("stage"))) || top.is_match(&when))
                .then(|| written_day(&when, start))
                .flatten()
        })
        .max();
    if dated.is_some() {
        return dated;
    }
    static DIGITS: OnceLock<Regex> = OnceLock::new();
    let digits = DIGITS.get_or_init(|| pattern(r"\d+"));
    list(data, "phases").iter().find_map(|phase| {
        let span = field(phase.get("weeks"));
        let numbers: Vec<i64> = digits
            .find_iter(&span)
            .filter_map(|m| m.as_str().parse().ok())
            .collect();
        if !top.is_match(&field(phase.get("stage"))) || numbers.len() < 2 {
            return None;
        }
        let end = *numbers.last()?;
        weeks
            .iter()
            .find(|week| week.number == end)
            .map(|week| week.date)
    })
}

fn late_practice(weeks: &[Week], data: &Map<String, Value>) -> Option<String> {
    let last = last_top_pick(weeks, data)?;
    let early = weeks.iter().any(|week| {
        week.date + Duration::days(7) <= last && practises(&format!("{}\n{}", week.main, week.side))
    });
    (!early).then(|| format!("no study week has a mock or practice interview before the last top-pick application goes out ({last}); add one in an earlier week"))
}

fn undated_drill_score(data: &Map<String, Value>) -> Option<String> {
    // A leap year, so that Feb 29 is a real day.
    let leap = NaiveDate::from_ymd_opt(2024, 1, 1)?;
    let undated = list(data, "measures").iter().any(|measure| {
        let baseline = field(measure.get("baseline"));
        if !field(measure.get("command")).contains("drill-score")
            || baseline.is_empty()
            || measure.get("baseline").and_then(Value::as_str) == Some("no data yet")
        {
            return false;
        }
        rules()
            .drill_start
            .captures(&baseline)
            .and_then(|found| found.name("from"))
            .and_then(|from| written_day(&baseline[from.start()..], leap))
            .is_none()
    });
    undated.then(|| "run `careerbrew jobs metric drill-score` and write the number and today's date as the baseline, or `no data yet` before the first sample".to_owned())
}

/// Practice gaps in a saved job-switch plan. Each says what is wrong and the next step.
/// A part the file does not have is never required here.
pub fn gaps(data: &Map<String, Value>) -> Vec<String> {
    let weeks = study_weeks(data);
    let mut problems: Vec<String> = unread_dates(data).collect();
    if !weeks.is_empty() {
        problems.extend(quiet_behavioral(&weeks, data));
        problems.extend(late_practice(&weeks, data));
        let day_one = field(data.get("before_start"));
        if !day_one.is_empty() && !starts_a_lesson(&day_one) {
            problems.push("the Day 1 line (`before_start`) names no command that starts the lessons; add `careerbrew teach next` to it".to_owned());
        }
    }
    problems.extend(undated_drill_score(data));
    problems.extend(crate::plan_rules::broken(&weeks, data));
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        serde_json::from_str(include_str!(
            "../../../tests/fixtures/job-switch/sample-plan.json"
        ))
        .unwrap()
    }

    fn problems(plan: &Value) -> Vec<String> {
        gaps(plan.as_object().unwrap())
    }

    /// A longer plan: behavioral every fifth week (four quiet weeks between), one mock in week 3.
    fn long() -> Value {
        let start = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
        let mut weeks: Vec<Value> = (1..=24)
            .map(|i| json!({"week": i, "date": (start + Duration::weeks(i - 1)).to_string(), "stage": "Study", "main": "Coding: timed set", "side": "System design: one design", "hours": 4}))
            .collect();
        weeks[2]["side"] = json!("System design: a practice interview");
        let mut plan = sample();
        plan["weeks"] = json!(weeks);
        plan["loop_coverage"] =
            json!({"system_design": [1], "behavioral": [5, 10, 15, 20], "deep_dive": [2]});
        plan
    }

    fn no_dates_in_when() -> Value {
        let mut plan = long();
        for company in plan["companies"].as_array_mut().unwrap() {
            company["when"] = company["stage"].clone();
        }
        plan["phases"] = json!([{"weeks": "3-9", "dates": "nine weeks", "stage": "Top pick", "do": "Apply", "check": "1 reply"}]);
        plan
    }

    fn with(key: &str, value: Value) -> Value {
        let mut plan = sample();
        plan[key] = value;
        plan
    }

    fn drill_baseline(text: &str) -> Value {
        let mut measures = sample()["measures"].clone();
        measures[1]["baseline"] = json!(text);
        measures
    }

    #[test]
    fn a_good_plan_has_no_problem() {
        let mut work_command = with("before_start", json!("Day 1: run /work (30 min)"));
        work_command["measures"] = drill_baseline("0 drills passed, Dec 21");
        // The screens measure stays: the second phase needs one.
        let mut drill_session = with(
            "before_start",
            json!("Start with `careerbrew drill session`"),
        );
        drill_session["measures"] = json!([sample()["measures"][0], sample()["measures"][3]]);
        let mut older_file = with("before_start", json!(""));
        older_file["measures"] = json!([]);
        let mut no_top_pick = with("companies", json!([]));
        no_top_pick["phases"] = json!([]);
        for week in no_top_pick["weeks"].as_array_mut().unwrap() {
            week["stage"] = json!("Study");
        }
        for (name, plan) in [
            ("sample", sample()),
            ("long", long()),
            ("top pick from the phases", no_dates_in_when()),
            ("work command and a written date", work_command),
            ("drill session and no drill measure", drill_session),
            ("older file with no day 1 line or measures", older_file),
            ("no top pick at all", no_top_pick),
        ] {
            assert_eq!(problems(&plan), Vec::<String>::new(), "{name}");
            assert_eq!(employer(&plan.to_string()), Ok(()), "{name}");
        }
    }

    #[test]
    fn each_gap_is_flagged_by_its_own_check_alone() {
        let mut coverage = sample();
        coverage["loop_coverage"]["behavioral"] = json!([1, 12]);
        let mut late_mock = sample();
        for week in late_mock["weeks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .take(9)
        {
            for part in ["main", "side", "check"] {
                let text = week[part]
                    .as_str()
                    .unwrap()
                    .replace("mock interview", "design")
                    .replace("Mock", "Design");
                week[part] = json!(text);
            }
        }
        for (plan, expected) in [
            (coverage, "weeks 2 to 11 have no behavioral drill; add one so that no more than 4 weeks in a row go without it"),
            (late_mock, "no study week has a mock or practice interview before the last top-pick application goes out (2027-03-01); add one in an earlier week"),
            (with("before_start", json!("Day 1: block 5 hours a week in your calendar.")), "the Day 1 line (`before_start`) names no command that starts the lessons; add `careerbrew teach next` to it"),
            (with("measures", drill_baseline("not measured yet")), "run `careerbrew jobs metric drill-score` and write the number and today's date as the baseline, or `no data yet` before the first sample"),
        ] {
            assert_eq!(problems(&plan), [expected]);
        }
    }

    /// The sample with one text changed: the problems must be that change alone.
    fn edited(place: &str, from: &str, to: &str) -> Value {
        let mut plan = sample();
        let text = plan.pointer(place).and_then(Value::as_str).unwrap();
        assert!(text.contains(from), "{place} has no `{from}`");
        let text = text.replacen(from, to, 1);
        *plan.pointer_mut(place).unwrap() = json!(text);
        plan
    }

    #[test]
    fn each_checklist_item_is_flagged_by_its_own_check_alone() {
        let mut unmeasured = sample();
        unmeasured["measures"].as_array_mut().unwrap().pop();
        for (plan, expected) in [
            (edited("/weeks/6/check", "Fail:", "Otherwise:"), "week 7 check: a go / no-go states one `Pass:` rule and one `Fail:` rule"),
            (edited("/phases/0/check", "at least 1 screen", "at least 2 screens"), "phases[0].check: the go / no-go pass rule differs from week 7; write the same `Pass:` rule in both"),
            (edited("/weeks/8/check", "fallback: Coho", "fallback: the next Yes company"), "week 9 check: the fallback names no company that the plan marks Yes or Region; name one"),
            (edited("/measures/2/pivot", "from 8 warm-ups", "from 3 warm-ups"), "measures[2].pivot: at a 20% reply rate, no reply from 3 warm-ups happens more than one time in five; apply to 8 or more"),
            (edited("/weeks/9/side", "behavioral shrinks", "all blocks stay"), "week 10: real interviews get 1 to 2 hours, and the week says which study block shrinks"),
            (edited("/weeks/10/main", "AI design", "design"), "the top pick has an AI design or practical round; score one practice of it in a Top pick week"),
            (edited("/weeks/11/main", "mock interview", "timed set"), "no Top pick week has a scored coding mock; add one"),
            (edited("/weeks/0/check", "outside work", "soon"), "week 1 books no practice partner outside work; book one there"),
            (edited("/weeks/2/check", "below 3", "after that"), "week 3 check: say what happens below the score"),
            (unmeasured, "phases[1].check: no measure has a target in its weeks; add one"),
        ] {
            assert_eq!(problems(&plan), [expected]);
        }
    }

    #[test]
    fn each_phase_repeats_the_rule_of_its_own_weeks() {
        let mut silent = sample();
        silent["phases"][0]["check"] = json!("Drill score 0.70 by Feb 15");
        assert_eq!(
            problems(&silent),
            ["phases[0].check: the go / no-go of week 7 is not repeated; write the same `Pass:` rule here"]
        );
        let mut two_rules = sample();
        two_rules["weeks"][11]["check"] = json!(format!(
            "{}. Go / no-go: Pass: 1 onsite. Fail: send the next wave",
            two_rules["weeks"][11]["check"].as_str().unwrap()
        ));
        two_rules["phases"][1]["check"] =
            json!("Go / no-go by week 11: Pass: 1 onsite. Fail: send the next wave");
        assert_eq!(problems(&two_rules), Vec::<String>::new());
    }

    #[test]
    fn a_score_counts_for_the_practice_it_names() {
        let mut plan = sample();
        plan["weeks"][11]["side"] = json!("Behavioral: mock interview on scope");
        plan["weeks"][11]["check"] =
            json!("Your practice partner scores the behavioral mock 4 of 5, below 4: retell it");
        assert_eq!(
            problems(&plan),
            ["no Top pick week has a scored coding mock; add one"]
        );
    }

    #[test]
    fn a_score_can_name_the_practical_round() {
        for (label, named) in [
            ("AI practical", "practical"),
            ("AI practical coding", "practical"),
            ("AI practical coding", "coding"),
        ] {
            let mut plan = sample();
            plan["weeks"][9]["main"] = json!(format!("{label}: mock interview"));
            plan["weeks"][9]["side"] = json!("Behavioral: mock interview on scope");
            plan["weeks"][9]["check"] = json!(format!(
                "Your practice partner scores the {named} mock 4 of 5, below 4: redo it"
            ));
            assert_eq!(problems(&plan), Vec::<String>::new(), "{label}, {named}");
        }
    }

    #[test]
    fn a_number_before_the_result_keeps_the_round_of_a_score() {
        let coding = "no Top pick week has a scored coding mock; add one";
        for (named, result, expected) in [
            ("coding", "4 of 5", Vec::new()),
            ("coding", "4/5", Vec::new()),
            ("behavioral", "4 of 5", vec![coding]),
            (
                "behavioral",
                "4 out of 5, then plans a coding mock",
                vec![coding],
            ),
        ] {
            let mut plan = sample();
            plan["weeks"][11]["side"] = json!("Behavioral: mock interview on scope");
            plan["weeks"][11]["check"] = json!(format!(
                "Your practice partner scores the 45-minute {named} mock {result}, below 4: redo it"
            ));
            assert_eq!(problems(&plan), expected, "{named} {result}");
        }
    }

    #[test]
    fn a_warm_up_pivot_fails_when_no_warm_up_is_listed() {
        let mut plan = sample();
        for company in plan["companies"].as_array_mut().unwrap() {
            if company["stage"] == "Warm-up" {
                company["stage"] = json!("Top pick");
                company["when"] = json!("Top pick · Mon Mar 1");
            }
        }
        let expected =
            "measures[2].pivot counts 8 warm-ups and the plan lists 0; add the missing companies";
        assert!(problems(&plan).contains(&expected.to_owned()));
    }

    #[test]
    fn a_warm_up_pivot_needs_the_applications_it_counts() {
        let mut plan = sample();
        let companies = plan["companies"].as_array_mut().unwrap();
        companies.retain(|row| row["company"] != "Woodgrove");
        assert_eq!(
            problems(&plan),
            ["measures[2].pivot counts 8 warm-ups and the plan lists 7; add the missing companies"]
        );
    }

    #[test]
    fn a_warm_up_employer_listed_twice_counts_once() {
        let mut plan = sample();
        let companies = plan["companies"].as_array_mut().unwrap();
        companies
            .retain(|row| !["Woodgrove", "Lucerne"].contains(&row["company"].as_str().unwrap()));
        let mut again = companies
            .iter()
            .find(|row| row["stage"] == "Warm-up")
            .unwrap()
            .clone();
        // The Command center reads two cases of one name as one employer.
        let name = again["company"].as_str().unwrap().to_uppercase();
        again["company"] = json!(name);
        companies.push(again);
        let expected =
            "measures[2].pivot counts 8 warm-ups and the plan lists 6; add the missing companies";
        assert!(problems(&plan).contains(&expected.to_owned()));
    }

    #[test]
    fn two_employers_that_differ_in_the_legal_ending_count_twice() {
        let mut plan = sample();
        let companies = plan["companies"].as_array_mut().unwrap();
        let mut names = ["Acme Inc.", "Acme LLC"].into_iter();
        for row in companies.iter_mut().filter(|row| row["stage"] == "Warm-up") {
            if let Some(name) = names.next() {
                row["company"] = json!(name);
            }
        }
        let found = problems(&plan);
        assert!(
            !found.iter().any(|problem| problem.contains("warm-ups")),
            "{found:?}"
        );
    }

    #[test]
    fn a_drill_score_start_needs_a_dated_number_or_the_empty_sample_marker() {
        for baseline in [
            "0.4",
            "2026-12-21",
            "none as of Dec 21",
            "no data yet on Dec 21",
            "no  data yet",
            "0.4 on 2027-02-30",
            "2nd attempt on 2027-02-01; score not measured",
        ] {
            let plan = with("measures", drill_baseline(baseline));
            assert_eq!(problems(&plan).len(), 1, "{baseline}");
        }
        for baseline in [
            "no data yet",
            "0.4 on 2027-02-01",
            "0 on 2027-02-01",
            "40% on Feb 1",
            "0.6 (Dec 21, 2026)",
        ] {
            let plan = with("measures", drill_baseline(baseline));
            assert_eq!(problems(&plan), Vec::<String>::new(), "{baseline}");
        }
    }

    #[test]
    fn a_week_that_sends_the_person_to_their_employer_is_refused_by_place() {
        let mut plan = sample();
        plan["weeks"][1]["check"] =
            json!("Ask your employer to confirm the résumé line about the migration");
        assert_eq!(
            employer(&plan.to_string()),
            Err(refusal("plan.weeks.1.check"))
        );
        // It is the skill's check, not a plan gap.
        assert_eq!(problems(&plan), Vec::<String>::new());
    }

    #[test]
    fn each_clear_employer_pair_is_refused() {
        for line in [
            "Speak to your current supervisor about whether your résumé claim is accurate.",
            "Check with HR before the interview.",
        ] {
            assert_eq!(employer(line), Err(refusal("text.line.1")), "{line}");
        }
    }

    #[test]
    fn a_negated_or_unrelated_line_passes_the_safety_net() {
        for line in [
            "Do not ask your manager about your résumé.",
            "Never tell your boss about the job search.",
            "Ask the hiring manager about the interview.",
            "Ask your manager for feedback on the design.",
        ] {
            assert_eq!(employer(line), Ok(()), "{line}");
        }
    }

    /// The long plan with one top-pick company applying on `monday` and only the named practice lines.
    fn last_day_on(monday: &str, mains: &[(usize, &str)]) -> Value {
        let mut plan = long();
        plan["weeks"][2]["side"] = json!("System design: one design");
        for (number, text) in mains {
            plan["weeks"][number - 1]["main"] = json!(text);
        }
        let mut company = sample()["companies"][1].clone();
        company["when"] = json!(format!("Top pick · {monday}"));
        plan["companies"] = json!([company]);
        // The third measure counts warm-ups, and this plan lists none.
        plan["measures"].as_array_mut().unwrap().remove(2);
        plan
    }

    #[test]
    fn practice_needs_a_real_interview_drill_in_an_earlier_week() {
        let mock = (9, "System design: mock interview");
        let cases: [&[(usize, &str)]; 3] = [
            // The week of the last application, not an earlier one.
            &[(7, "System design: mock interview")],
            // Only a booking.
            &[(3, "Admin: Book a practice interview for week 8"), mock],
            // A test double.
            &[(3, "Coding: Mock the cache dependency"), mock],
        ];
        for mains in cases {
            let got = problems(&last_day_on("Mon Feb 15", mains));
            assert_eq!(got.len(), 1, "{mains:?}");
            assert!(got[0].contains("mock or practice interview"), "{mains:?}");
        }
    }

    #[test]
    fn the_phase_fallback_counts_to_its_last_week_and_never_from_its_start() {
        for (span, mock_week) in [("4–7", 5), ("4", 7)] {
            let mut plan = last_day_on(
                "Mon Feb 15",
                &[(mock_week, "System design: mock interview")],
            );
            plan["companies"] = json!([]);
            plan["phases"] = json!([{"weeks": span, "dates": "", "stage": "Top pick", "do": "Apply each Monday", "check": ""}]);
            assert_eq!(problems(&plan), Vec::<String>::new(), "{span}");
        }
    }

    #[test]
    fn a_help_flag_does_not_start_a_lesson() {
        for line in [
            "Run `careerbrew day run --help`",
            "Run careerbrew teach next -h today",
        ] {
            assert_eq!(
                problems(&with("before_start", json!(line))).len(),
                1,
                "{line}"
            );
        }
    }

    #[test]
    fn resume_the_document_is_never_read_as_the_verb() {
        for text in [
            "Update your resume from home.",
            "I am applying for jobs.",
            "Send the resume the recruiter asked for.",
        ] {
            assert!(!work_words(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn resume_the_verb_is_work_talk() {
        for text in [
            "Resume the run.",
            "Resume from the saved state.",
            "Save a checkpoint to resume later.",
        ] {
            assert_eq!(work_words(text), Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn work_text_with_job_search_words_is_named() {
        assert_eq!(
            work_words(
                "Lesson: rehearse for Friday's Mock-Interview, then update your résumé and CVs."
            ),
            ["interview", "résumé", "CV"]
        );
        assert_eq!(
            work_words("Job_search block, then the hiring managers"),
            ["job search", "hiring manager"]
        );
    }

    #[test]
    fn the_old_card_label_is_named() {
        assert_eq!(
            work_words("Name the levers. Follow-ups ask about queueing and rate limits."),
            ["follow-ups ask"]
        );
        assert_eq!(
            work_words("Name the levers. A follow-up asks about queueing."),
            ["follow-up asks"]
        );
        assert_eq!(
            work_words("Name the levers. To go deeper, ask about queueing."),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn a_refusal_never_prints_a_supplied_key() {
        let plan = json!({"Sample private note": "Ask HR about your CV."});
        assert_eq!(employer(&plan.to_string()), Err(refusal("plan.#1")));
    }

    #[test]
    fn a_combining_accent_is_read_as_the_letter() {
        let line = "Ask your manager about your re\u{301}sume\u{301}.";
        assert_eq!(employer(line), Err(refusal("text.line.1")));
    }

    #[test]
    fn the_employer_check_tells_the_verb_from_the_document() {
        assert_eq!(
            employer("Ask your manager to resume the stalled build."),
            Ok(())
        );
        for line in [
            "Ask your manager about your resume.",
            "Ask your manager about your résumé.",
        ] {
            assert_eq!(employer(line), Err(refusal("text.line.1")), "{line}");
        }
    }

    #[test]
    fn resume_before_a_work_verb_is_work_talk() {
        assert_eq!(
            work_words("Resume indexing after the update."),
            Vec::<&str>::new()
        );
        for text in [
            "Update your resume indexing.",
            "Send your résumé after the update.",
        ] {
            assert!(!work_words(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_repeated_company_counts_once_as_the_command_center_reads_it() {
        let mut plan = last_day_on("Mon Feb 15", &[]);
        let dated = plan["companies"][0].clone();
        let mut asked = dated.clone();
        asked["canada"] = json!("ask");
        asked["company"] = json!(dated["company"].as_str().unwrap().to_uppercase());
        plan["companies"] = json!([asked, dated]);
        plan["phases"] = json!([]);
        assert_eq!(problems(&plan), Vec::<String>::new());
    }

    #[test]
    fn a_week_date_in_another_form_is_named() {
        for date in ["20270104", "٢٠٢٧-٠١-٠٤"] {
            let mut plan = sample();
            plan["weeks"][0]["date"] = json!(date);
            let got = problems(&plan);
            assert!(
                got[0].starts_with("weeks[0].date: write it as YYYY-MM-DD"),
                "{date}"
            );
        }
    }

    #[test]
    fn work_talk_is_left_alone() {
        for text in [
            "Resume the queue from the last offset and rank the candidate results.",
            "Design a rate limiter; the worker will resume after a crash. Notes from a user interview.",
            "Cut a release candidate, then review the CVE list and the resumption plan.",
            "",
        ] {
            assert_eq!(work_words(text), Vec::<&str>::new(), "{text}");
        }
    }
}
