//! Issue #9: the person's own directions on the week page of the one-to-one.
//! `work/one-to-one/directions.yaml` is a list in the order of priority.
//! careerbrew reads it and never writes or sorts it. With no file, the week
//! page stays as `week_page` writes it without this module.

use super::week_page::{DONE, LED};
use careerbrew_vault::store::Store;
use chrono::{Days, NaiveDate};
use serde_json::{json, Value};
use std::path::Path;

pub(super) const FILE: &str = "work/one-to-one/directions.yaml";
const INDEX: &str = "work/one-to-one/index.md";
const TITLE: &str = "# One-to-one weeks";
pub(super) const OTHER: &str = "Other";
const NEXT: &str = "Next";
const NOTES: [&str; 2] = ["Notes", "Action items"];
/// The mark of a planned line that this step wrote.
const PLANNED: &str = "- [next] ";

pub(super) struct Direction {
    pub(super) name: String,
    words: Vec<String>,
}

/// The directions in the order of the file. `Ok(None)` is no file.
pub(super) fn load(root: &Path) -> Result<Option<Vec<Direction>>, String> {
    let read = careerbrew_feed::read_yaml(root, FILE, json!(null))
        .map_err(|_| format!("{FILE} cannot be read; check its YAML"))?;
    if read.is_null() {
        return Ok(None);
    }
    let Some(rows) = read.as_array() else {
        return Err(format!(
            "{FILE} is not a list; start each entry with `- name:`"
        ));
    };
    let mut found = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let number = index + 1;
        let name = row["name"].as_str().unwrap_or("").trim();
        let reserved = NOTES
            .iter()
            .chain([&OTHER, &LED, &DONE])
            .any(|r| *r == name);
        if name.is_empty() || name.contains('\n') || reserved {
            return Err(format!(
                "{FILE}: entry {number} needs a `name` of one line that is no heading of the page"
            ));
        }
        let listed = |key: &str| -> Vec<String> {
            row[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|word| word.trim().to_lowercase())
                .filter(|word| !word.is_empty())
                .collect()
        };
        let mut words = [listed("projects"), listed("words")].concat();
        if words.is_empty() {
            words.push(name.to_lowercase());
        }
        found.push(Direction {
            name: name.to_owned(),
            words,
        });
    }
    Ok((!found.is_empty()).then_some(found))
}

/// Whether `word` stands in `text` with no letter or digit beside it.
fn has(text: &str, word: &str) -> bool {
    let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    text.match_indices(word).any(|(at, _)| {
        edge(text[..at].chars().next_back()) && edge(text[at + word.len()..].chars().next())
    })
}

/// The first direction of the file that a line names, else "Other".
pub(super) fn of<'a>(directions: &'a [Direction], text: &str) -> &'a str {
    let lower = text.to_lowercase();
    directions
        .iter()
        .find(|d| d.words.iter().any(|word| has(&lower, word)))
        .map_or(OTHER, |d| &d.name)
}

fn position(page: &[String], name: &str) -> Option<usize> {
    let heading = format!("## {name}");
    page.iter().position(|line| *line == heading)
}

/// The section of one direction, placed before every later one.
fn section(page: &mut Vec<String>, directions: &[Direction], name: &str) {
    if position(page, name).is_some() {
        return;
    }
    let later = directions
        .iter()
        .map(|d| d.name.as_str())
        .chain([OTHER])
        .skip_while(|other| *other != name)
        .skip(1)
        .chain(NOTES);
    let before = later.filter_map(|other| position(page, other)).min();
    let mut block = vec![format!("## {name}")];
    for part in [LED, DONE, NEXT] {
        block.extend([String::new(), format!("### {part}")]);
    }
    match before {
        Some(at) => {
            block.push(String::new());
            page.splice(at..at, block);
        }
        None => {
            page.push(String::new());
            page.extend(block);
        }
    }
}

/// Give the page a section for each direction, in the order of the file.
/// The two empty headings of a page without directions go away.
pub(super) fn prepare(page: &mut Vec<String>, directions: &[Direction]) {
    for name in [LED, DONE] {
        let Some(at) = position(page, name) else {
            continue;
        };
        let end = page[at + 1..]
            .iter()
            .position(|l| l.starts_with("## "))
            .map_or(page.len(), |n| at + 1 + n);
        if page[at + 1..end].iter().all(|l| l.trim().is_empty()) {
            page.drain(at..end);
        }
    }
    for direction in directions {
        section(page, directions, &direction.name);
    }
}

/// The `##` and `###` headings over a line.
pub(super) fn over(page: &[String], at: usize) -> (Option<&str>, Option<&str>) {
    let mut part = None;
    for line in page[..at].iter().rev() {
        if let Some(name) = line.strip_prefix("## ") {
            return (Some(name), part);
        }
        part = part.or_else(|| line.strip_prefix("### "));
    }
    (None, part)
}

/// Add a line at the end of one part of one direction.
pub(super) fn add(
    page: &mut Vec<String>,
    directions: &[Direction],
    name: &str,
    part: &str,
    line: String,
) {
    section(page, directions, name);
    let start = position(page, name).unwrap_or(0);
    let mut end = page[start + 1..]
        .iter()
        .position(|l| l.starts_with("## "))
        .map_or(page.len(), |n| start + 1 + n);
    let heading = format!("### {part}");
    let start = match page[start..end].iter().position(|l| *l == heading) {
        Some(at) => start + at,
        None => {
            page.splice(end..end, [heading, String::new()]);
            end += 2;
            end - 2
        }
    };
    let end = page[start + 1..end]
        .iter()
        .position(|l| l.starts_with("### "))
        .map_or(end, |n| start + 1 + n);
    let last = page[start..end]
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(start, |n| start + n);
    page.insert(last + 1, line);
}

/// Make the planned lines of the page those of the last sent update.
pub(super) fn plan(page: &mut Vec<String>, directions: &[Direction], planned: &[&str]) {
    let mut wanted: Vec<(&str, String)> = Vec::new();
    for text in planned {
        let row = (of(directions, text), format!("{PLANNED}{text}"));
        if !wanted.contains(&row) {
            wanted.push(row);
        }
    }
    let mut kept = Vec::new();
    let mut at = 0;
    while at < page.len() {
        let (name, part) = over(page, at);
        if part == Some(NEXT) && page[at].starts_with(PLANNED) {
            let row = wanted
                .iter()
                .position(|(n, line)| Some(*n) == name && *line == page[at]);
            match row.filter(|row| !kept.contains(row)) {
                Some(row) => kept.push(row),
                None => {
                    page.remove(at);
                    continue;
                }
            }
        }
        at += 1;
    }
    for (row, (name, line)) in wanted.iter().enumerate() {
        if !kept.contains(&row) {
            add(page, directions, name, NEXT, line.clone());
        }
    }
}

/// The empty headings of a week with a one-to-one. Their text is the person's.
pub(super) fn notes(page: &mut Vec<String>) {
    for name in NOTES {
        if position(page, name).is_none() {
            page.extend([String::new(), format!("## {name}")]);
        }
    }
}

/// Whether the one-to-one log holds a meeting of this week.
pub(super) fn met(rows: &[Value], monday: NaiveDate) -> bool {
    let next = monday.checked_add_days(Days::new(7));
    rows.iter().any(|row| {
        row["meeting"]
            .as_str()
            .and_then(|day| day.parse::<NaiveDate>().ok())
            .is_some_and(|day| day >= monday && next.is_some_and(|next| day < next))
    })
}

/// The index page: each week page, newest first. Other lines of it stay.
pub(super) fn index(store: &Store, root: &Path) -> Option<()> {
    let folder = root.join("work/one-to-one");
    let mut weeks: Vec<String> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let day = name.strip_prefix("week-")?.strip_suffix(".md")?;
            day.parse::<NaiveDate>().ok().map(|_| day.to_owned())
        })
        .collect();
    weeks.sort_unstable_by(|a, b| b.cmp(a));
    let path = root.join(INDEX);
    let saved = store.read_text(&path, None, false).ok()?;
    let mut lines = vec![TITLE.to_owned(), String::new()];
    lines.extend(
        weeks
            .iter()
            .map(|day| format!("- [Week of {day}](week-{day}.md)")),
    );
    let own = saved.as_deref().unwrap_or("").lines().filter(|line| {
        !line.trim().is_empty() && *line != TITLE && !line.starts_with("- [Week of ")
    });
    lines.extend(own.map(str::to_owned));
    let text = lines.join("\n") + "\n";
    if saved.as_deref() != Some(text.as_str()) {
        store.write_text(&path, &text).ok()?;
    }
    Some(())
}
