//! The claim check of a career draft (issues #7 and #9): each claim is
//! sourced, labeled or failing, is marked led or executed, and is compared
//! with the manager's latest rating. The checks use no model and read only
//! the proof store, the collected evidence, the month lists and
//! `work/rating.json`.

use crate::claims::{self, Proof};
use careerbrew_vault::store::Store;
use chrono::{Datelike, NaiveDate};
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

/// What `work collect` and the month lists saved about a link.
pub struct Collected {
    /// The title of each link.
    titles: BTreeMap<String, String>,
    /// The day a pull request merged or a ticket closed, in the user's zone.
    closed: BTreeMap<String, NaiveDate>,
    zone: Tz,
}

/// The day of a saved time in the user's zone. A time with no offset is
/// already the user's.
fn local_day(text: &str, zone: Tz) -> Option<NaiveDate> {
    let (naive, offset) = crate::when::parse(text).ok()?;
    Some(match offset {
        Some(offset) => crate::when::fixed(naive, offset)
            .with_timezone(&zone)
            .date_naive(),
        None => naive.date(),
    })
}

impl Collected {
    fn title(&mut self, row: &Value) {
        if let (Some(url), Some(title)) = (row["url"].as_str(), row["title"].as_str()) {
            self.titles
                .insert(claims::address(url).to_owned(), title.to_owned());
        }
    }

    fn close(&mut self, row: &Value, at: &str) {
        let day = row[at].as_str().and_then(|t| local_day(t, self.zone));
        if let (Some(url), Some(day)) = (row["url"].as_str(), day) {
            self.closed.insert(claims::address(url).to_owned(), day);
        }
    }
}

/// The collected evidence and the merged pull requests of the month lists.
/// `None` is an evidence log that cannot be read.
pub fn collected(store: &Store, root: &Path, zone: Tz) -> Option<Collected> {
    let rows = store
        .read_jsonl(&root.join("work/evidence.jsonl"), false)
        .ok()?;
    let mut out = Collected {
        titles: BTreeMap::new(),
        closed: BTreeMap::new(),
        zone,
    };
    // A month list is a cache: one that cannot be read gives no date.
    let months = std::fs::read_dir(root.join("work/proofs/months"));
    // Later months replace earlier entries for the same link. The log wins last.
    let mut files: Vec<_> = months.into_iter().flatten().flatten().collect();
    files.sort_by_key(|file| file.file_name());
    for file in files {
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
            out.title(row);
            out.close(
                row,
                if row["closedAt"].is_string() {
                    "closedAt"
                } else {
                    "at"
                },
            );
        }
    }
    for row in rows.iter().map(careerbrew_setup::value::from_canon) {
        out.title(&row);
        match row["kind"].as_str() {
            Some("github") => out.close(&row, "merged_at"),
            Some("jira") => out.close(&row, "at"),
            _ => (),
        }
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
        "period" => {
            "the date does not match a cited merge or close date. The proof window applies only when no such date is known"
        }
        "message-date" => "the date in the line is not the day of the linked message",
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

/// The first and last day of one piece of a claim.
type Span = (NaiveDate, NaiveDate);

/// A date the line names: `(year, month, day)`, each as far as it is written.
type Named = (Option<i32>, u32, Option<u32>);

/// The days of each proof: the merge or close dates collected for its links,
/// and the date of the proof where there is none. A line that links some of a
/// proof's sources takes the dates of those only.
fn spans(proofs: &[&Proof], links: &[&str], collected: &Collected) -> Vec<Span> {
    let day = |text: &str| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok();
    let mut out = Vec::new();
    for proof in proofs {
        let cited = proof.urls.iter().any(|u| links.contains(&u.as_str()));
        let closed: Vec<Span> = proof
            .urls
            .iter()
            .filter(|u| !cited || links.contains(&u.as_str()))
            .filter_map(|url| collected.closed.get(url.as_str()))
            .map(|day| (*day, *day))
            .collect();
        if !closed.is_empty() {
            out.extend(closed);
        } else if let (Some(start), Some(end)) = (day(&proof.start), day(&proof.end)) {
            out.push((start, end));
        }
    }
    out
}

/// The written dates: an ISO date or month, "month day" and "day month".
/// The dates a line names and the numbers that are no count both read these.
fn date_patterns() -> [String; 3] {
    let months = MONTHS.join("|");
    let day = r"(0?[1-9]|[12]\d|3[01])(?:st|nd|rd|th)?";
    let year = r"(?:,?\s+((?:19|20)\d\d))?";
    // "3 may" is rarely a date: day first needs another month.
    let day_first = months.replace("|may|", "|");
    [
        r"\b(\d{4})-(\d{2})(?:-(\d{2}))?\b".to_owned(),
        format!(r"\b({months})\s+{day}\b{year}"),
        format!(r"\b{day}\s+({day_first})\b{year}"),
    ]
}

// Keep the month as a period and the quantity as a count in "3 November reports".
fn separate_quantity(prose: &str) -> std::borrow::Cow<'_, str> {
    let quantity = pattern(&format!(
        r"\b(\d+)\s+({})\s+(reports|reviews|tickets|issues|releases|deployments|incidents|requests|commits|prs)\b",
        MONTHS.join("|")
    ));
    quantity.replace_all(prose, |m: &regex::Captures| {
        let before = &prose[..m.get(0).unwrap().start()];
        if matches!(
            before.split_whitespace().next_back(),
            Some("on" | "by" | "since" | "until" | "from")
        ) {
            m[0].to_owned()
        } else {
            format!("{} in {} {}", &m[1], &m[2], &m[3])
        }
    })
}

/// The months and dates of a line with no links, in lower case.
fn named_dates(prose: &str) -> Vec<Named> {
    let separated = separate_quantity(prose);
    let prose = separated.as_ref();
    let number = |text: &str| text.parse::<u32>().unwrap_or(0);
    let month = |name: &str| MONTHS.iter().position(|m| *m == name).unwrap_or(0) as u32 + 1;
    let part = |found: &regex::Captures, at: usize| found.get(at).map(|m| number(m.as_str()));
    let [iso, month_day, day_month] = date_patterns();
    let mut out = Vec::new();
    for found in pattern(&iso).captures_iter(prose) {
        out.push((
            part(&found, 1).map(|y| y as i32),
            number(&found[2]),
            part(&found, 3),
        ));
    }
    for found in pattern(&month_day).captures_iter(prose) {
        out.push((
            part(&found, 3).map(|y| y as i32),
            month(&found[1]),
            part(&found, 2),
        ));
    }
    for found in pattern(&day_month).captures_iter(prose) {
        out.push((
            part(&found, 3).map(|y| y as i32),
            month(&found[2]),
            part(&found, 1),
        ));
    }
    let months = MONTHS.join("|");
    let in_month = format!(r"\b(?:in|during)\s+({months})\b(?:,?\s+((?:19|20)\d\d))?");
    for found in pattern(&in_month).captures_iter(prose) {
        out.push((part(&found, 2).map(|y| y as i32), month(&found[1]), None));
    }
    out
}

/// Whether one of the days of the spans is the named date.
fn on(spans: &[Span], (year, month, day): Named) -> bool {
    spans.iter().any(|(start, end)| {
        start.iter_days().take_while(|at| at <= end).any(|at| {
            year.is_none_or(|y| at.year() == y)
                && at.month() == month
                && day.is_none_or(|d| at.day() == d)
        })
    })
}

/// The day of each linked Slack message: a permalink ends in `p` and the
/// message's time in seconds and microseconds.
fn message_days(links: &[&str], zone: Tz) -> Vec<Span> {
    let permalink = pattern(r"slack\.com/archives/[A-Za-z0-9]+/p(\d{10})\d{6}");
    links
        .iter()
        .filter_map(|link| permalink.captures(link)?[1].parse().ok())
        .filter_map(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map(|at| at.with_timezone(&zone).date_naive())
        .map(|day| (day, day))
        .collect()
}

/// The counts of a line: its numbers that are no date, year, key or link.
fn counts(prose: &str) -> Vec<String> {
    let dates = pattern(&format!(
        r"{}|\b(?:{})\s+\d{{4}}\b|[a-z][a-z0-9]*-\d+|#\d+|\b(?:19|20)\d\d\b",
        date_patterns().join("|"),
        MONTHS.join("|")
    ));
    let separated = separate_quantity(prose);
    let rest = dates.replace_all(&separated, " ");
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
        let messages = message_days(&links, collected.zone);
        let mut rules = Vec::new();
        if found.is_empty() && !labeled {
            rules.push("no-source");
        }
        if !found.is_empty() {
            let mut days = spans(&found, &links, collected);
            days.extend(&messages);
            if !named_dates(&prose).into_iter().all(|date| on(&days, date)) {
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
        // A date may also be the merge or close date of another link.
        if !messages.is_empty() {
            let mut days = messages.clone();
            days.extend(
                links
                    .iter()
                    .filter_map(|u| collected.closed.get(*u))
                    .map(|day| (*day, *day)),
            );
            if !named_dates(&prose).into_iter().all(|date| on(&days, date)) {
                rules.push("message-date");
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
