//! The shape of the daily update against the ones the user sent (#103).
//! Every check is a hint: none of them blocks a send.

use crate::pm_checks::Check;
use crate::pm_learn;
use crate::Result;
use std::path::Path;

/// How many sent updates the writer copies the shape of.
pub const RECENT: usize = 2;

/// How far back a sent update is looked for.
const LOOKBACK_DAYS: i64 = 14;

/// What the writer of a draft does; `careerbrew day send --sources` prints it.
pub const RULES: &[&str] = &[
    "read each session's transcript, also an archived one, when its handoff is empty",
    "check each claim live (pull request state, ticket status) before you write it",
    "copy the shape of the sent updates: bold project names, first-person lines with numbers, the biggest first, one short reason why it helps",
    "keep one project order in Today and Tomorrow",
    "keep each unfinished promise in Tomorrow, or give it a 'moved:' reason",
    "write no status words in brackets",
];

const STATUS_WORDS: &[&str] = &[
    "blocked",
    "done",
    "in progress",
    "in review",
    "not started",
    "pending",
    "todo",
    "wip",
];

/// The last sent updates before `today`, newest first, as `(day, text)`.
pub fn recent_sent(root: &Path, today: chrono::NaiveDate) -> Result<Vec<(String, String)>> {
    let retained = pm_learn::retained_sent_days(root)?;
    let mut found = Vec::new();
    for back in 1..=LOOKBACK_DAYS {
        let day = (today - chrono::Duration::days(back))
            .format("%Y-%m-%d")
            .to_string();
        if !retained.contains(&day) && !root.join(pm_learn::sent_relative(&day)).exists() {
            continue;
        }
        if let Some(text) = pm_learn::pm_sent_text(root, &day)? {
            found.push((day, text));
            if found.len() == RECENT {
                break;
            }
        }
    }
    Ok(found)
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Other,
    Today,
    Tomorrow,
}

fn section(line: &str) -> Option<Section> {
    let bare = line
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '#' | '*' | '_' | ':'))
        .to_lowercase();
    match bare.as_str() {
        "today" => Some(Section::Today),
        "tomorrow" => Some(Section::Tomorrow),
        _ => None,
    }
}

/// The project a top-level line is about: a leading bold name, or the text
/// before the first colon.
fn project(line: &str) -> Option<String> {
    if line.starts_with(char::is_whitespace) {
        return None;
    }
    let line = ["- ", "* ", "• "]
        .iter()
        .find_map(|bullet| line.strip_prefix(bullet))
        .unwrap_or(line);
    let name = match line.strip_prefix("**") {
        Some(rest) => rest.split_once("**")?.0,
        None => line.split_once(": ")?.0,
    };
    let name = name.trim().trim_end_matches(':').trim().to_lowercase();
    let generic = ["", "moved", "next", "yesterday's promise"];
    (name.chars().count() <= 40 && !generic.contains(&name.as_str())).then_some(name)
}

/// The projects of one section, in order, each once.
fn projects(text: &str, wanted: Section) -> Vec<String> {
    let mut at = Section::Other;
    let mut found: Vec<String> = Vec::new();
    for line in text.lines() {
        if let Some(next) = section(line) {
            at = next;
        } else if at == wanted {
            if let Some(name) = project(line) {
                if !found.contains(&name) {
                    found.push(name);
                }
            }
        }
    }
    found
}

/// A status word in brackets, not the label of a link.
fn has_status_word(line: &str) -> bool {
    let line = line.to_lowercase();
    STATUS_WORDS.iter().any(|word| {
        line.contains(&format!("({word})"))
            || line
                .match_indices(&format!("[{word}]"))
                .any(|(at, hit)| !line[at + hit.len()..].starts_with('('))
    })
}

/// Whether `text` has `name` as whole words, not as part of another word.
fn names(text: &str, name: &str) -> bool {
    let letter = |found: Option<char>| found.is_some_and(char::is_alphanumeric);
    text.match_indices(name).any(|(at, hit)| {
        !letter(text[..at].chars().next_back()) && !letter(text[at + hit.len()..].chars().next())
    })
}

/// The hints for `draft`, given the newest sent update.
pub fn checks(draft: &str, last: Option<&str>) -> Vec<Check> {
    let mut found = Vec::new();
    for line in draft.lines().filter(|line| has_status_word(line)) {
        found.push(Check {
            rule: "status-word",
            line: line.to_owned(),
            fix: "say what happened in words, not a status in brackets",
        });
    }
    let today = projects(draft, Section::Today);
    let tomorrow = projects(draft, Section::Tomorrow);
    let shared_today: Vec<_> = today
        .iter()
        .filter(|name| tomorrow.contains(name))
        .collect();
    let shared_tomorrow: Vec<_> = tomorrow
        .iter()
        .filter(|name| today.contains(name))
        .collect();
    if shared_today != shared_tomorrow {
        found.push(Check {
            rule: "project-order",
            line: "Tomorrow".to_owned(),
            fix: "use the same project order in Today and Tomorrow",
        });
    }
    let named = draft.to_lowercase();
    for name in projects(last.unwrap_or_default(), Section::Tomorrow) {
        if !names(&named, &name) {
            found.push(Check {
                rule: "dropped-promise",
                line: name,
                fix: "keep the promised project, or say 'moved:' and why",
            });
        }
    }
    found
}
