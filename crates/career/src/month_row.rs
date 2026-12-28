//! One month's row of a grading document (issues #6 and #8): the judged proofs
//! of the month and the user's own notes. Every line has a link or says
//! `(self-reported)`, so `work proofs list --check` reads it. The row holds no
//! score, and careerbrew writes it nowhere.

use crate::claims;
use chrono::{Months, NaiveDate};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The days of a `YYYY-MM` month.
#[derive(Clone, Copy)]
pub struct Month {
    pub first: NaiveDate,
    pub last: NaiveDate,
}

impl Month {
    pub fn parse(text: &str) -> Option<Self> {
        let first = NaiveDate::parse_from_str(&format!("{text}-01"), "%Y-%m-%d")
            .ok()
            .filter(|day| day.format("%Y-%m").to_string() == text)?;
        let last = first.checked_add_months(Months::new(1))?.pred_opt()?;
        Some(Self { first, last })
    }

    pub fn name(&self) -> String {
        self.first.format("%Y-%m").to_string()
    }

    pub fn holds(&self, day: NaiveDate) -> bool {
        self.first <= day && day <= self.last
    }
}

/// The user's own note of the month.
pub struct Note {
    pub title: String,
    pub links: Vec<String>,
}

/// What a row may hold: past work, a plan, or both.
#[derive(Clone, Copy, PartialEq)]
pub enum When {
    Past,
    Current,
    Next,
}

impl When {
    /// `None` is a month after the next one: it gets no row.
    pub fn of(month: Month, today: NaiveDate) -> Option<Self> {
        let next = today
            .format("%Y-%m-01")
            .to_string()
            .parse::<NaiveDate>()
            .ok()?
            .checked_add_months(Months::new(1))?;
        Some(if month.last < today {
            Self::Past
        } else if month.holds(today) {
            Self::Current
        } else if month.first == next {
            Self::Next
        } else {
            return None;
        })
    }
}

pub struct Row {
    /// The Markdown of the row.
    pub text: String,
    /// The claims with the link of a judged proof.
    pub sourced: usize,
    pub claims: usize,
    /// The month has a collected item or a sourced accomplishment.
    pub covered: bool,
    /// The links of every passed proof, as `link` writes them.
    pub links: BTreeSet<String>,
}

/// What the sources say of a month, beside the proof records.
#[derive(Default)]
pub struct Sources {
    /// The merge or close day of a link: it decides the month of its work.
    pub done: BTreeMap<String, NaiveDate>,
    /// A source list of this month holds at least one item.
    pub listed: bool,
}

/// A link without its trailing slash or punctuation.
pub fn link(url: &str) -> String {
    url.trim_end_matches(['/', '.', ',', ';', ')']).to_owned()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn day(value: &Value) -> Option<NaiveDate> {
    value.as_str()?.parse().ok()
}

fn retired(row: &Value) -> bool {
    match &row["retired"] {
        Value::Null => false,
        Value::Bool(retired) => *retired,
        Value::Object(why) => !why.is_empty(),
        _ => true,
    }
}

/// The row of `month` from the proof records, the notes of that month and what
/// its sources say.
pub fn row(month: Month, when: When, records: &[Value], notes: &[Note], sources: &Sources) -> Row {
    let proofs = claims::judged(records);
    let mut done = Vec::new();
    let mut plan = Vec::new();
    let mut sourced = 0;
    let mut listed = sources.listed;
    let mut links = BTreeSet::new();
    // A plan holds the work still open since this month.
    let since = match when {
        When::Next => month.first.checked_sub_months(Months::new(1)),
        _ => Some(month.first),
    }
    .unwrap_or(month.first);
    let mut judged: Vec<&Value> = records
        .iter()
        .filter(|row| row["verdict"] == "pass" && !retired(row))
        .collect();
    judged.sort_by_key(|row| (day(&row["end"]), row["claim"].as_str()));
    for record in judged {
        let claim = one_line(record["claim"].as_str().unwrap_or(""));
        let urls: Vec<&str> = record["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|source| source["url"].as_str())
            .filter(|url| !url.is_empty())
            .collect();
        // Also a claim of another month has its work: it is not unproven.
        links.extend(urls.iter().map(|url| link(url)));
        let status = record["status"].as_str().unwrap_or("");
        let is_pull = |u: &str| u.contains("/pull/") || u.contains("/merge_requests/");
        let pull = urls.iter().any(|url| is_pull(url));
        let done_on = |url: &str| sources.done.get(&link(url)).copied();
        // A closed pull request merged nothing; a closed ticket is done.
        let finished = matches!(status, "shipped" | "merged") || (status == "closed" && !pull);
        // The newest merge or close of any link. Open work with a pull
        // request still unmerged is not done because another link is.
        let open = !finished
            && urls
                .iter()
                .any(|url| is_pull(url) && done_on(url).is_none());
        let newest = urls
            .iter()
            .filter_map(|url| Some((done_on(url)?, *url)))
            .max_by_key(|(day, _)| *day)
            .filter(|_| !open);
        let merged = newest.map(|(day, _)| day);
        let Some(end) = merged.or_else(|| day(&record["end"])) else {
            continue;
        };
        let list = if finished && when != When::Next && month.holds(end) {
            &mut done
        } else if !finished
            // Merged work is not a plan, whatever an old proof says.
            && merged.is_none()
            && status != "closed"
            && when != When::Past
            && end >= since
            && day(&record["start"]).is_some_and(|start| start <= month.last)
        {
            &mut plan
        } else {
            continue;
        };
        if claim.is_empty() {
            continue;
        }
        // The line shows the link that decided the month, else the first.
        list.push(match newest.map(|(_, url)| url).or(urls.first().copied()) {
            Some(url) => {
                sourced += 1;
                format!("- {claim}, {url} {}", claims::label(&proofs, url))
            }
            None => format!("- {claim} (self-reported)"),
        });
    }
    // A sourced accomplishment is a source of the month too.
    listed |= done.iter().any(|line| !line.ends_with("(self-reported)"));
    if when != When::Next {
        for note in notes {
            let mut line = format!("- {}", one_line(&note.title));
            for link in &note.links {
                line.push_str(&format!(", {link}"));
            }
            done.push(format!("{line} (self-reported)"));
        }
    }
    let claims = done.len() + plan.len();
    let mut text = format!(
        "# Grading row {}\n## Coverage: {sourced} of {claims} claims sourced\n",
        month.name()
    );
    if !listed && when != When::Next {
        text.push_str("## No source for this month: what you add is self-reported\n");
    }
    for (title, lines) in [("Accomplishments", done), ("Plan", plan)] {
        if !lines.is_empty() {
            text.push_str(&format!("## {title}\n{}\n", lines.join("\n")));
        }
    }
    if claims == 0 {
        text.push_str("## No claim for this month\n");
    }
    text.push_str("## Scores: not changed\n");
    Row {
        text,
        sourced,
        claims,
        covered: listed,
        links,
    }
}
