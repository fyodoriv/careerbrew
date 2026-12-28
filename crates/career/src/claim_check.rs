//! The claim check of a career draft (issues #7 and #9): each claim is
//! sourced, labeled or failing, is marked led or executed, and is compared
//! with the manager's latest rating. The checks use no model and read only
//! the proof store, the collected evidence and `work/rating.json`.

use crate::claims::{self, Proof};
use careerbrew_vault::store::Store;
use chrono::Datelike;
use chrono_tz::Tz;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

const LEVELS: &[&str] = &["below", "meets", "exceeds"];
const SHAPE: &str = "a rating needs date (YYYY-MM-DD), source and level (below, meets or exceeds); areas maps a name to one of these levels";

/// The manager's latest rating.
pub struct Rating {
    pub date: String,
    pub source: String,
    pub level: String,
    pub text: String,
    pub areas: BTreeMap<String, String>,
}

impl Rating {
    /// A rating from a file's mapping. The error says which shape is expected.
    pub fn parse(value: &Value) -> Result<Self, &'static str> {
        let word = |key: &str| value[key].as_str().unwrap_or("").trim().to_owned();
        let (date, source, level) = (word("date"), word("source"), word("level"));
        let dated =
            date.len() == 10 && chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").is_ok();
        if !dated || source.is_empty() || !LEVELS.contains(&level.as_str()) {
            return Err(SHAPE);
        }
        let mut areas = BTreeMap::new();
        match &value["areas"] {
            Value::Null => (),
            Value::Object(rows) => {
                for (name, level) in rows {
                    let level = level.as_str().filter(|l| LEVELS.contains(l)).ok_or(SHAPE)?;
                    areas.insert(name.trim().to_lowercase(), level.to_owned());
                }
            }
            _ => return Err(SHAPE),
        }
        Ok(Self {
            date,
            source,
            level,
            text: word("text"),
            areas,
        })
    }

    pub fn value(&self) -> Value {
        json!({"date":self.date,"source":self.source,"level":self.level,
               "text":self.text,"areas":self.areas})
    }

    /// The line a draft shows first.
    pub fn line(&self) -> String {
        let mut line = format!(
            "Manager rating: {} ({}, source: {})",
            self.level, self.date, self.source
        );
        let below: Vec<&str> = self
            .areas
            .iter()
            .filter(|(_, level)| *level == "below")
            .map(|(name, _)| name.as_str())
            .collect();
        if !below.is_empty() {
            line.push_str(&format!(". Below the bar: {}", below.join(", ")));
        }
        if !self.text.is_empty() {
            line.push_str(&format!(". {}", self.text.replace('\n', " ")));
        }
        line
    }
}

pub fn rating_path(root: &Path) -> std::path::PathBuf {
    root.join("work/rating.json")
}

/// The stored rating. No file is no rating; `Err` is a file that is there
/// and cannot be read.
pub fn rating(store: &Store, root: &Path) -> Result<Option<Rating>, &'static str> {
    const BROKEN: &str =
        "work/rating.json cannot be read; save the rating again with `work proofs save`";
    let text = store
        .read_text(&rating_path(root), None, false)
        .map_err(|_| BROKEN)?;
    let Some(text) = text else { return Ok(None) };
    let value = serde_json::from_str(&text).map_err(|_| BROKEN)?;
    Rating::parse(&value).map(Some).map_err(|_| BROKEN)
}

/// The draft with the rating first, after its title. No rating changes nothing.
pub fn with_rating(store: &Store, root: &Path, draft: String) -> String {
    let line = match rating(store, root) {
        Ok(None) => return draft,
        Ok(Some(rating)) => rating.line(),
        Err(why) => why.to_owned(),
    };
    let block = format!("> {line}\n");
    match draft.split_once("\n\n") {
        Some((title, rest)) if title.starts_with('#') => format!("{title}\n\n{block}\n{rest}"),
        _ => format!("{block}\n{draft}"),
    }
}

/// Evidence for this draft check, indexed by normalized source link.
#[derive(Default)]
pub struct Collected {
    titles: BTreeMap<String, String>,
    closed: BTreeMap<String, String>,
}

impl Collected {
    fn source(&mut self, row: &Value, stamp: Option<&str>, zone: Tz) {
        let Some(url) = row["url"].as_str().map(claims::address) else {
            return;
        };
        if let Some(title) = row["title"].as_str() {
            self.titles.insert(url.to_owned(), title.to_owned());
        }
        if let Some((time, offset)) = stamp.and_then(|t| crate::when::parse(t).ok()) {
            let day = match offset {
                Some(offset) => crate::when::fixed(time, offset)
                    .with_timezone(&zone)
                    .date_naive(),
                None => time.date(),
            };
            self.closed.insert(url.to_owned(), day.to_string());
        }
    }
}

/// Read optional monthly sources first so the evidence log has priority.
pub fn collected(store: &Store, root: &Path, zone: Tz) -> Option<Collected> {
    let rows = store
        .read_jsonl(&root.join("work/evidence.jsonl"), false)
        .ok()?;
    let mut out = Collected::default();
    let months = std::fs::read_dir(root.join("work/proofs/months"));
    for file in months.into_iter().flatten().flatten() {
        if !file.file_type().is_ok_and(|kind| kind.is_file())
            || file.path().extension().is_none_or(|ext| ext != "json")
        {
            continue;
        }
        let saved = store
            .read_text(&file.path(), None, false)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        for row in saved.iter().flat_map(|s| s["sources"].as_array()).flatten() {
            let stamp = row["closedAt"].as_str().or_else(|| row["at"].as_str());
            out.source(row, stamp, zone);
        }
    }
    for row in rows.iter().map(careerbrew_setup::value::from_canon) {
        let stamp = match row["kind"].as_str() {
            Some("jira") => row["at"].as_str(),
            Some("github") => row["merged_at"].as_str(),
            _ => None,
        };
        out.source(&row, stamp, zone);
    }
    Some(out)
}

/// What the check says about one claim line.
pub struct Claim {
    pub line: usize,
    pub status: &'static str,
    pub led: bool,
    pub rules: Vec<&'static str>,
}

/// What to do about each rule.
pub fn fix(rule: &str) -> &'static str {
    match rule {
        "no-source" => {
            "add the link of a judged proof, or label it (self-reported) or (self-measured)"
        }
        "period" => "the month or date in the line is outside the date of its proof",
        "ticket-title" => "the ticket key is not in the collected title of the linked pull request",
        "shipped-no-record" => {
            "shipped or fixed needs a release record or a closed ticket; merged is not enough"
        }
        "count-scope" => "the count is not in the metric of its proof, or the line does not name that metric's scope",
        "led-no-people" => {
            "led needs a proof with role led that names the people who moved (co_owners)"
        }
        "claim-not-done" => {
            "the proof store says this is not done: do not write it in the past tense"
        }
        "over-rating" => "the line says more than the manager's rating",
        _ => "",
    }
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const STRONG: &[&str] = &[
    "strong",
    "strongly",
    "exceeds",
    "exceeded",
    "outstanding",
    "excellent",
    "exceptional",
];

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

/// Prefer close dates for cited sources, falling back to the proof window.
fn spans<'a>(
    proofs: &[&'a Proof],
    links: &[&str],
    collected: &'a Collected,
) -> Vec<(&'a str, &'a str)> {
    let mut out = Vec::new();
    for proof in proofs {
        let cited = proof.urls.iter().any(|u| links.contains(&u.as_str()));
        let before = out.len();
        for url in &proof.urls {
            if cited && !links.contains(&url.as_str()) {
                continue;
            }
            if let Some(day) = collected.closed.get(url) {
                out.push((day.as_str(), day.as_str()));
            }
        }
        if out.len() == before {
            out.push((proof.start.as_str(), proof.end.as_str()));
        }
    }
    out
}

/// Whether some proof's days overlap `from..=to` (ISO text sorts by date).
fn overlaps(days: &[(&str, &str)], from: &str, to: &str) -> bool {
    days.iter()
        .any(|&(start, end)| !start.is_empty() && start <= to && end >= from)
}

/// Whether each month and date the line names agrees with its proofs.
fn period_holds(days: &[(&str, &str)], prose: &str) -> bool {
    let iso = pattern(r"\b(\d{4}-\d{2})(-\d{2})?\b");
    for found in iso.captures_iter(prose) {
        let text = &found[0];
        let (from, to) = if found.get(2).is_some() {
            (text.to_owned(), text.to_owned())
        } else {
            (format!("{text}-01"), format!("{text}-31"))
        };
        if !overlaps(days, &from, &to) {
            return false;
        }
    }
    let named = pattern(&format!(
        r"\b(?:in|during)\s+({})\b(?:\s+(\d{{4}}))?",
        MONTHS.join("|")
    ));
    let holds = named.captures_iter(prose).all(|found| {
        let month = MONTHS.iter().position(|m| *m == &found[1]).unwrap_or(0) as u32 + 1;
        let year = found.get(2).and_then(|y| y.as_str().parse::<i32>().ok());
        days.iter().any(|&(start, end)| {
            let day = |text: &str| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok();
            let (Some(start), Some(end)) = (day(start), day(end)) else {
                return false;
            };
            let count = |d: chrono::NaiveDate| d.year() * 12 + d.month0() as i32;
            (count(start)..=count(end))
                .any(|at| at % 12 + 1 == month as i32 && year.is_none_or(|y| at / 12 == y))
        })
    });
    holds
}

/// The counts of a line: its numbers that are no date, year, key or link.
fn counts(prose: &str) -> Vec<String> {
    let dates = pattern(&format!(
        r"\b\d{{4}}-\d{{2}}(?:-\d{{2}})?\b|\b(?:{})\s+\d{{1,4}}\b|[a-z][a-z0-9]*-\d+|#\d+|\b(?:19|20)\d\d\b",
        MONTHS.join("|")
    ));
    let rest = dates.replace_all(prose, " ");
    pattern(r"\b\d+(?:[.,]\d+)*\b")
        .find_iter(&rest)
        .map(|n| n.as_str().replace(',', ""))
        .collect()
}

fn over_rating(rating: &Rating, words: &[&str], prose: &str) -> bool {
    let named: Vec<&str> = rating
        .areas
        .iter()
        .filter(|(name, _)| !name.is_empty() && prose.contains(name.as_str()))
        .map(|(_, level)| level.as_str())
        .collect();
    let lowest = LEVELS
        .iter()
        .find(|level| named.contains(level))
        .copied()
        .unwrap_or(rating.level.as_str());
    let strong = words.iter().any(|w| STRONG.contains(w)) || prose.contains("above expectations");
    let led = words.iter().any(|w| matches!(*w, "led" | "drove"));
    (strong && lowest != "exceeds") || (led && named.contains(&"below"))
}

/// Each claim of the draft: every line but headings, code fences, table rules
/// and lead-ins that end with a colon.
pub fn check(
    proofs: &[Proof],
    collected: &Collected,
    rating: Option<&Rating>,
    draft: &str,
) -> Vec<Claim> {
    let marker = pattern(r"^(?:[-*+>]|\d+[.)])\s+");
    let link = pattern(r#"https?://[^\s()\[\]<>"'|]+"#);
    let key = pattern(r"\b[A-Z][A-Z0-9]+-\d+\b");
    let mut fenced = false;
    let mut out = Vec::new();
    for (index, raw) in draft.lines().enumerate() {
        let line = raw.trim();
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let body = marker.replace(line, "");
        let rule_line = body.chars().all(|c| "-=|: _*".contains(c));
        if fenced || line.starts_with('#') || rule_line || body.ends_with(':') {
            continue;
        }
        let lower = body.to_lowercase();
        let links: Vec<&str> = link
            .find_iter(&body)
            .map(|m| claims::address(m.as_str()))
            .collect();
        let found: Vec<&Proof> = proofs
            .iter()
            .filter(|p| {
                p.urls.iter().any(|u| links.contains(&u.as_str()))
                    || (!p.claim.is_empty() && lower.contains(&p.claim))
            })
            .collect();
        let labeled = ["(self-reported)", "(self-measured)", "[self-reported]"]
            .iter()
            .any(|label| lower.contains(label));
        let prose = link.replace_all(&lower, " ");
        let words: Vec<&str> = prose
            .split(|c: char| !(c.is_alphanumeric() || c == '-'))
            .collect();
        let led = !found.is_empty() && found.iter().all(|p| p.role == "led" && p.others);
        let mut rules = Vec::new();
        if found.is_empty() && !labeled {
            rules.push("no-source");
        }
        if !found.is_empty() {
            if !period_holds(&spans(&found, &links, collected), &prose) {
                rules.push("period");
            }
            // A count is backed only where the line also names its scope.
            let stored: Vec<String> = found
                .iter()
                .filter(|p| prose.contains(&p.scope.to_lowercase()))
                .flat_map(|p| counts(&p.metric.to_lowercase()))
                .collect();
            if counts(&prose).iter().any(|n| !stored.contains(n)) {
                rules.push("count-scope");
            }
        }
        let outside = link.replace_all(&body, " ");
        let keys: Vec<&str> = key.find_iter(&outside).map(|m| m.as_str()).collect();
        let pulls: Vec<&&str> = links
            .iter()
            .filter(|u| u.contains("/pull/") || u.contains("/merge_requests/"))
            .collect();
        if !pulls.is_empty()
            && keys.iter().any(|k| {
                !pulls.iter().any(|u| {
                    collected
                        .titles
                        .get(**u)
                        .is_some_and(|t| key.find_iter(t).any(|m| m.as_str() == *k))
                })
            })
        {
            rules.push("ticket-title");
        }
        let says = |list: &[&str]| words.iter().any(|w| list.contains(w));
        if says(&["shipped", "fixed", "released"]) && !found.iter().any(|p| p.released) {
            rules.push("shipped-no-record");
        }
        if says(&["led"]) && !led {
            rules.push("led-no-people");
        }
        if claims::hints(proofs, line)
            .iter()
            .any(|hint| hint.0 == "claim-not-done")
        {
            rules.push("claim-not-done");
        }
        if rating.is_some_and(|rating| over_rating(rating, &words, &prose)) {
            rules.push("over-rating");
        }
        out.push(Claim {
            line: index + 1,
            status: if !rules.is_empty() {
                "failing"
            } else if !found.is_empty() {
                "sourced"
            } else if lower.contains("(self-measured)") {
                "self-measured"
            } else {
                "self-reported"
            },
            led,
            rules,
        });
    }
    out
}
