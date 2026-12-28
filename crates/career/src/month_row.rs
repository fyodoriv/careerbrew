//! One month's row of a grading document (issue #6): the judged proofs of the
//! month and the user's own notes. Every line has a link or says
//! `(self-reported)`, so `work proofs list --check` reads it. The row holds no
//! score, and careerbrew writes it nowhere.

use crate::claims;
use chrono::{Months, NaiveDate};
use serde_json::Value;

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

/// The row of `month` from the proof records and the notes of that month.
pub fn row(month: Month, when: When, records: &[Value], notes: &[Note]) -> Row {
    let proofs = claims::judged(records);
    let mut done = Vec::new();
    let mut plan = Vec::new();
    let mut sourced = 0;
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
        let url = record["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|source| source["url"].as_str())
            .find(|url| !url.is_empty());
        let status = record["status"].as_str().unwrap_or("");
        let pull = url.is_some_and(|u| u.contains("/pull/") || u.contains("/merge_requests/"));
        // A closed pull request merged nothing; a closed ticket is done.
        let finished = matches!(status, "shipped" | "merged") || (status == "closed" && !pull);
        let Some(end) = day(&record["end"]) else {
            continue;
        };
        let list = if finished && when != When::Next && month.holds(end) {
            &mut done
        } else if !finished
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
        list.push(match url {
            Some(url) => {
                sourced += 1;
                format!("- {claim}, {url} {}", claims::label(&proofs, url))
            }
            None => format!("- {claim} (self-reported)"),
        });
    }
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
    }
}
