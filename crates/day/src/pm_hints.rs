//! Hints for the daily update draft that read saved records: the standup
//! items of the day (#44). Every answer is advice; none blocks a save or a
//! send.
//!
//! No state: every call reads the files under its data root.
use crate::clock::read_map_yaml;
use crate::pm_checks::Check;
use crate::{casefold_full, standup};
use serde_json::Value;
use std::path::Path;

/// Words of a title that do not tell two items apart.
const COMMON: &[&str] = &[
    "with", "from", "into", "that", "this", "when", "then", "than", "make", "update", "support",
    "page", "work", "task", "item",
];

/// One of the user's own rows on the day's standup board.
struct Item {
    title: String,
    status: String,
    project: String,
    /// Keys, project, repos and aliases: any one of them names the item.
    names: Vec<String>,
}

fn words(text: &str) -> Vec<String> {
    casefold_full(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn text_of(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or_default().trim().to_owned()
}

/// The user's rows of the board saved on `day`; none for another day.
fn own_items(root: &Path, day: &str) -> Vec<Item> {
    let Some(saved) = standup::load_rows(root) else {
        return Vec::new();
    };
    if !saved["saved_at"]
        .as_str()
        .is_some_and(|at| at.starts_with(day))
    {
        return Vec::new();
    }
    let me = standup::cfg(root).map_or_else(Vec::new, |cfg| cfg.me);
    saved["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            let owner = casefold_full(&text_of(row, "owner"));
            row["mine"] == true
                || owner == "me"
                || (!owner.is_empty() && me.iter().any(|name| casefold_full(name) == owner))
        })
        .map(|row| {
            let project = text_of(row, "project");
            let mut names = vec![project.clone()];
            for key in ["keys", "repos", "aliases"] {
                names.extend(
                    row[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
            }
            Item {
                title: text_of(row, "title"),
                status: text_of(row, "status"),
                project,
                names,
            }
        })
        .filter(|item| !item.title.is_empty())
        .collect()
}

/// True when `text` names the item: a key, project, repo or alias, or at
/// least half of the telling words of its title.
fn covers(item: &Item, text: &str) -> bool {
    let have = words(text);
    let has_name = |name: &String| {
        let want = words(name);
        !want.is_empty() && have.windows(want.len()).any(|seen| seen == want.as_slice())
    };
    if item.names.iter().any(has_name) {
        return true;
    }
    let title = words(&item.title);
    let mut telling = title
        .iter()
        .filter(|word| word.chars().count() > 3 && !COMMON.contains(&word.as_str()))
        .collect::<Vec<_>>();
    if telling.is_empty() {
        telling = title.iter().collect();
    }
    let found = telling.iter().filter(|word| have.contains(word)).count();
    found > 0 && found * 2 >= telling.len()
}

fn left_out(items: &[Item], text: &str) -> Vec<Check> {
    items
        .iter()
        .filter(|item| !covers(item, text))
        .map(|item| Check {
            rule: "standup-left-out",
            line: item.title.clone(),
            fix: "your standup lists this item: add a line for it",
        })
        .collect()
}

/// Every hint for the text about to be saved or sent.
pub fn for_day(root: &Path, day: &str, text: &str) -> Vec<Check> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    left_out(&own_items(root, day), text)
}

/// With `pm_standup_draft` on, the draft follows the standup board: one line
/// per own project or item in board order, then the other recorded work.
/// A recorded line is kept as it is. A first-person line with the board
/// status stands in for an item with no recorded work.
pub fn arrange(root: &Path, day: &str, lines: Vec<String>) -> Vec<String> {
    let on = read_map_yaml(&root.join("settings.yaml"))
        .is_some_and(|settings| settings.get("pm_standup_draft") == Some(&Value::Bool(true)));
    if !on {
        return lines;
    }
    let items = own_items(root, day);
    if items.is_empty() {
        return lines;
    }
    let (fixed, mut rest): (Vec<_>, Vec<_>) = lines
        .into_iter()
        .partition(|line| line.starts_with(crate::pm_report::PROMISE));
    let mut out = fixed;
    let first = out.len();
    for item in &items {
        if out[first..].iter().any(|line| covers(item, line)) {
            continue;
        }
        let label = if item.project.is_empty() {
            &item.title
        } else {
            &item.project
        };
        let at = rest.iter().position(|line| {
            line.split_once(':')
                .is_some_and(|(head, _)| casefold_full(head) == casefold_full(label))
                || covers(item, line)
        });
        out.push(match at {
            Some(at) => rest.remove(at),
            None => {
                let what = if item.project.is_empty() {
                    "this".to_owned()
                } else {
                    item.title.clone()
                };
                if item.status.is_empty() || item.status == "not given" {
                    format!("{label}: I have {what} on my standup list.")
                } else {
                    format!("{label}: I have {what} at {}.", item.status)
                }
            }
        });
    }
    out.extend(rest);
    out
}
