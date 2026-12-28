//! The plan's yes/no checklist that a program can read (issue 1497). The list is in
//! `skills/careerbrew-switch-strategy/SKILL.md`. A part the file does not have is never required.

use crate::plan_checks::{field, list, pattern, Week};
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::OnceLock;

/// The smallest warm-up wave where no reply at all is a signal: 0.8 to the power of 8 is under one in five.
const MIN_WARM_UPS: u32 = 8;

struct Patterns {
    pass: Regex,
    fail: Regex,
    fallback: Regex,
    silent_wave: Regex,
    interview_hours: Regex,
    shrinks: Regex,
    ai_round: Regex,
    coding_mock: Regex,
    partner_booked: Regex,
    scored: Regex,
    below: Regex,
    week: Regex,
    number: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        pass: pattern(r"(?i)\bpass:"),
        fail: pattern(r"(?i)\bfail:"),
        fallback: pattern(r"(?i)\bfallback:((?:[^);.]|\.\S)*)"),
        silent_wave: pattern(
            r"(?i)\b(?:0|no) (?:screens?|repl(?:y|ies))\b[^0-9.;]*?\bfrom (\d+) warm-?ups?",
        ),
        interview_hours: pattern(
            r"(?i)\b(?:screens|onsites|real interviews) \((\d+(?:\.\d+)?) h\b",
        ),
        shrinks: pattern(r"(?i)\bshrinks?\b"),
        ai_round: pattern(r"(?i)\bAI\b[^,;.]*?\b(?:design|practical)\b"),
        coding_mock: pattern(r"(?i)\bcoding: mock\b|\b(?:live[ -])?coding mock\b"),
        partner_booked: pattern(r"(?i)\bbook\b[^.;\n]*\boutside work\b"),
        scored: pattern(r"(?i)\bscores\b"),
        below: pattern(r"(?i)\bbelow\b"),
        week: pattern(r"(?i)\bweek (\d+)"),
        number: pattern(r"\d+"),
    })
}

fn go_no_go(text: &str) -> bool {
    text.to_lowercase().replace(" / ", "/").contains("go/no-go")
}

/// The `Pass:` rule of a text with exactly one `Pass:` and one `Fail:`, ready to compare.
fn pass_rule(text: &str) -> Option<String> {
    let found = patterns();
    if found.pass.find_iter(text).count() != 1 || found.fail.find_iter(text).count() != 1 {
        return None;
    }
    let rest = &text[found.pass.find(text)?.end()..];
    let rule = &rest[..found.fail.find(rest).map_or(rest.len(), |m| m.start())];
    Some(rule.trim_matches([' ', '.', ';', ',']).to_lowercase())
}

fn one_pass_and_fail(weeks: &[Week], data: &Map<String, Value>) -> Vec<String> {
    let needs = "a go / no-go states one `Pass:` rule and one `Fail:` rule";
    let mut problems = Vec::new();
    let mut rules = Vec::new();
    for week in weeks.iter().filter(|week| go_no_go(&week.check)) {
        match pass_rule(&week.check) {
            Some(rule) => rules.push((week.number, rule)),
            None => problems.push(format!("week {} check: {needs}", week.number)),
        }
    }
    for (i, phase) in list(data, "phases").iter().enumerate() {
        let check = field(phase.get("check"));
        if !go_no_go(&check) {
            continue;
        }
        let Some(rule) = pass_rule(&check) else {
            problems.push(format!("phases[{i}].check: {needs}"));
            continue;
        };
        if let Some((number, _)) = rules.iter().find(|(_, other)| *other != rule) {
            problems.push(format!("phases[{i}].check: the go / no-go pass rule differs from week {number}; write the same `Pass:` rule in both"));
        }
    }
    problems
}

/// The companies an application can go to.
fn open_companies(data: &Map<String, Value>) -> impl Iterator<Item = &Value> {
    list(data, "companies")
        .iter()
        .filter(|row| matches!(row["canada"].as_str(), Some("yes" | "region")))
}

fn named_fallbacks(weeks: &[Week], data: &Map<String, Value>) -> Vec<String> {
    let names: Vec<String> = open_companies(data)
        .map(|row| field(row.get("company")).to_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    weeks
        .iter()
        .filter(|week| {
            patterns().fallback.captures_iter(&week.check).any(|found| {
                let text = found[1].to_lowercase();
                !names.iter().any(|name| text.contains(name.as_str()))
            })
        })
        .map(|week| format!("week {} check: the fallback names no company that the plan marks Yes or Region; name one", week.number))
        .collect()
}

fn warm_up_size(data: &Map<String, Value>) -> Vec<String> {
    let listed = open_companies(data)
        .filter(|row| field(row.get("stage")).eq_ignore_ascii_case("warm-up"))
        .count();
    let mut problems = Vec::new();
    for (i, measure) in list(data, "measures").iter().enumerate() {
        let pivot = field(measure.get("pivot"));
        let Some(count) = patterns()
            .silent_wave
            .captures(&pivot)
            .and_then(|found| found[1].parse::<u32>().ok())
        else {
            continue;
        };
        if count < MIN_WARM_UPS {
            problems.push(format!("measures[{i}].pivot: at a 20% reply rate, no reply from {count} warm-ups happens more than one time in five; apply to {MIN_WARM_UPS} or more"));
        } else if listed > 0 && listed < count as usize {
            problems.push(format!("measures[{i}].pivot counts {count} warm-ups and the plan lists {listed}; add the missing companies"));
        }
    }
    problems
}

fn interview_time(weeks: &[Week]) -> Vec<String> {
    let found = patterns();
    weeks
        .iter()
        .filter(|week| {
            let text = format!("{}\n{}", week.main, week.side);
            let hours: Vec<f64> = found
                .interview_hours
                .captures_iter(&text)
                .filter_map(|m| m[1].parse().ok())
                .collect();
            let all = format!("{text}\n{}", week.check);
            !hours.is_empty()
                && (!(1.0..=2.0).contains(&hours.iter().sum::<f64>())
                    || !found.shrinks.is_match(&all))
        })
        .map(|week| format!("week {}: real interviews get 1 to 2 hours, and the week says which study block shrinks", week.number))
        .collect()
}

/// The Top pick weeks, where the loops happen: the special round and a coding mock are scored there.
fn top_pick_practice(weeks: &[Week], data: &Map<String, Value>) -> Vec<String> {
    let found = patterns();
    let top: Vec<&Week> = weeks
        .iter()
        .filter(|week| week.stage.eq_ignore_ascii_case("top pick"))
        .collect();
    if top.is_empty() {
        return Vec::new();
    }
    let scored = |wanted: &Regex| {
        top.iter().any(|week| {
            wanted.is_match(&format!("{}\n{}", week.main, week.side))
                && found.scored.is_match(&week.check)
        })
    };
    let mut problems = Vec::new();
    let ai = open_companies(data).any(|row| {
        field(row.get("stage")).eq_ignore_ascii_case("top pick")
            && found.ai_round.is_match(&field(row.get("rounds")))
    });
    if ai && !scored(&found.ai_round) {
        problems.push("the top pick has an AI design or practical round; score one practice of it in a Top pick week".to_owned());
    }
    if !scored(&found.coding_mock) {
        problems.push("no Top pick week has a scored coding mock; add one".to_owned());
    }
    problems
}

fn partner(weeks: &[Week]) -> Vec<String> {
    let found = patterns();
    let scored: Vec<&Week> = weeks
        .iter()
        .filter(|week| found.scored.is_match(&week.check))
        .collect();
    let mut problems = Vec::new();
    if let (Some(first), false) = (weeks.first(), scored.is_empty()) {
        let text = format!("{}\n{}\n{}", first.main, first.side, first.check);
        if !found.partner_booked.is_match(&text) {
            problems.push(format!(
                "week {} books no practice partner outside work; book one there",
                first.number
            ));
        }
    }
    problems.extend(
        scored
            .iter()
            .filter(|week| !found.below.is_match(&week.check))
            .map(|week| {
                format!(
                    "week {} check: say what happens below the score",
                    week.number
                )
            }),
    );
    problems
}

/// A target after the first phase has a measure with a target inside that phase's weeks.
fn later_targets(data: &Map<String, Value>) -> Vec<String> {
    let found = patterns();
    let measures = list(data, "measures");
    if measures.is_empty() {
        return Vec::new();
    }
    let targets: Vec<u64> = measures
        .iter()
        .flat_map(|measure| {
            let target = field(measure.get("target"));
            found
                .week
                .captures_iter(&target)
                .filter_map(|m| m[1].parse().ok())
                .collect::<Vec<u64>>()
        })
        .collect();
    let mut problems = Vec::new();
    for (i, phase) in list(data, "phases").iter().enumerate().skip(1) {
        let span: Vec<u64> = found
            .number
            .find_iter(&field(phase.get("weeks")))
            .filter_map(|m| m.as_str().parse().ok())
            .collect();
        let (Some(first), Some(last)) = (span.first(), span.last()) else {
            continue;
        };
        if found.number.is_match(&field(phase.get("check")))
            && !targets.iter().any(|week| (first..=last).contains(&week))
        {
            problems.push(format!(
                "phases[{i}].check: no measure has a target in its weeks; add one"
            ));
        }
    }
    problems
}

pub(crate) fn broken(weeks: &[Week], data: &Map<String, Value>) -> Vec<String> {
    let mut problems = one_pass_and_fail(weeks, data);
    problems.extend(named_fallbacks(weeks, data));
    problems.extend(warm_up_size(data));
    problems.extend(interview_time(weeks));
    problems.extend(top_pick_practice(weeks, data));
    problems.extend(partner(weeks));
    problems.extend(later_targets(data));
    problems
}
