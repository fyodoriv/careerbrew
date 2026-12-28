//! Hints for the daily update draft that read saved records: the standup
//! items of the day (#44) and a company plugin's format file (#252). Every
//! answer is advice; none blocks a save or a send.
//!
//! No state: every call reads the files under its data root.
use crate::clock::read_map_yaml;
use crate::pm_checks::Check;
use crate::pm_text::{plain_hiding, Ticket};
use crate::{casefold_full, splitlines, standup, strip};
use serde_json::Value;
use std::path::{Component, Path};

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
            row["mine"] == true
                || careerbrew_career::standup::owner_is_me(&text_of(row, "owner"), &me)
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
    let mut out = left_out(&own_items(root, day), text);
    out.extend(format_checks(text));
    out
}

/// What a plugin's `pm_format` file may ask for.
#[derive(Default)]
struct Format {
    sections: Vec<String>,
    max_lines: Option<u64>,
    max_line_chars: Option<u64>,
}

fn format_check(rule: &'static str, line: String) -> Check {
    let fix = match rule {
        "format-missing-section" => "add the section your team's format asks for",
        "format-section-order" => "move the section to its place in your team's format",
        "format-unknown-section" => "your team's format has no such section",
        "format-too-long" => "shorten it: your team's format sets this limit",
        _ => "fix the plugin's pm_format file (sections, max_lines, max_line_chars); the other checks still ran",
    };
    Check { rule, line, fix }
}

/// The file `rel` of the plugin at `root`, or nothing when it is unsafe,
/// unreadable or not this shape.
fn read_format(root: &Path, rel: &Value) -> Option<Format> {
    let rel = Path::new(rel.as_str()?);
    let safe = !rel.as_os_str().is_empty()
        && rel
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    let file = root.join(rel);
    if !safe
        || !file
            .canonicalize()
            .ok()?
            .starts_with(root.canonicalize().ok()?)
    {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    let value =
        careerbrew_setup::value::from_canon(&careerbrew_vault::pyyaml_read::read(&text).ok()?);
    let mut format = Format::default();
    for (key, value) in value.as_object()? {
        let limit = || value.as_u64().filter(|limit| *limit > 0);
        match key.as_str() {
            "sections" => {
                for name in value.as_array()? {
                    let name = name.as_str()?.trim();
                    if name.is_empty() {
                        return None;
                    }
                    format.sections.push(name.to_owned());
                }
            }
            "max_lines" => format.max_lines = Some(limit()?),
            "max_line_chars" => format.max_line_chars = Some(limit()?),
            _ => return None,
        }
    }
    let empty =
        format.sections.is_empty() && format.max_lines.is_none() && format.max_line_chars.is_none();
    (!empty).then_some(format)
}

/// The heading a line holds, and whether its marks say it is one: `# Name`,
/// `**Name**`, `*Name*`, or a bare name.
fn heading(line: &str) -> (String, bool) {
    let line = line.trim_end_matches(':').trim_end();
    let hashed = line.trim_start_matches('#');
    let bold = line.len() > 2 && line.starts_with('*') && line.ends_with('*');
    let marked = bold || (hashed.len() < line.len() && hashed.starts_with(' '));
    let name = if bold { line.trim_matches('*') } else { hashed };
    (casefold_full(name.trim().trim_end_matches(':')), marked)
}

/// Each difference between `text` and the format, with its line number.
fn differences(format: &Format, text: &str) -> Vec<Check> {
    let wanted = format
        .sections
        .iter()
        .map(|name| casefold_full(name))
        .collect::<Vec<_>>();
    let mut out = Vec::new();
    let mut found = vec![false; wanted.len()];
    let (mut furthest, mut filled) = (0, 0_u64);
    for (at, raw) in splitlines(text).into_iter().enumerate() {
        let line = strip(&raw);
        if line.is_empty() {
            continue;
        }
        let shown = || format!("line {}: {line}", at + 1);
        filled += 1;
        if format
            .max_lines
            .is_some_and(|limit| filled.checked_sub(limit) == Some(1))
        {
            out.push(format_check("format-too-long", shown()));
        }
        if format
            .max_line_chars
            .is_some_and(|limit| line.chars().count() as u64 > limit)
        {
            out.push(format_check("format-too-long", shown()));
        }
        if wanted.is_empty() {
            continue;
        }
        let (name, marked) = heading(line);
        match wanted.iter().position(|section| *section == name) {
            Some(place) => {
                found[place] = true;
                if place < furthest {
                    out.push(format_check("format-section-order", shown()));
                }
                furthest = furthest.max(place);
            }
            None if marked => out.push(format_check("format-unknown-section", shown())),
            None => {}
        }
    }
    out.extend(
        format
            .sections
            .iter()
            .zip(found)
            .filter(|(_, found)| !found)
            .map(|(name, _)| {
                format_check("format-missing-section", format!("missing section: {name}"))
            }),
    );
    out
}

/// The checks of the first installed plugin that declares `pm_format`.
fn format_checks(text: &str) -> Vec<Check> {
    let plugins = careerbrew_setup::redaction::installed().unwrap_or_default();
    let Some((plugin, rel)) = plugins
        .iter()
        .find_map(|plugin| Some((plugin, plugin.manifest.get("pm_format")?)))
    else {
        return Vec::new();
    };
    match read_format(&plugin.root, rel) {
        Some(format) => differences(&format, text),
        None => vec![format_check(
            "format-file",
            format!("plugin {}: pm_format", plugin.name),
        )],
    }
}

/// The `pm_standup_draft` setting.
pub fn draft_follows_standup(root: &Path) -> bool {
    read_map_yaml(&root.join("settings.yaml"))
        .is_some_and(|settings| settings.get("pm_standup_draft") == Some(&Value::Bool(true)))
}

/// With `pm_standup_draft` on, the draft follows the standup board: one line
/// per own project or item, by `project_priority` (`ranked`) and then board
/// order, then the other recorded work.
/// A recorded line is kept as it is. A first-person line with the board
/// status stands in for an item with no recorded work.
pub fn arrange(root: &Path, day: &str, ranked: &[Value], lines: Vec<String>) -> Vec<String> {
    if !draft_follows_standup(root) {
        return lines;
    }
    // A board title gets the cleanup of the other made lines, so that
    // `day send` finds no reference without a link in it.
    let Ok(terms) = careerbrew_setup::redaction::terms_for_print(root) else {
        return lines;
    };
    let ticket = Ticket::new(ranked, &[]);
    let clean = |text: &str| plain_hiding(text, 70, &ticket, &terms);
    let mut items = own_items(root, day);
    items.sort_by_key(|item| {
        let project = casefold_full(&item.project);
        ranked
            .iter()
            .position(|entry| casefold_full(&text_of(entry, "name")) == project)
            .unwrap_or(ranked.len())
    });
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
        let (project, title) = (clean(&item.project), clean(&item.title));
        let label = if project.is_empty() { &title } else { &project };
        let at = rest.iter().position(|line| {
            line.split_once(':')
                .is_some_and(|(head, _)| casefold_full(head) == casefold_full(label))
                || covers(item, line)
        });
        if let Some(at) = at {
            out.push(rest.remove(at));
            continue;
        }
        if label.is_empty() {
            continue; // Nothing is left of the title to say.
        }
        let what = if project.is_empty() || title.is_empty() {
            "this"
        } else {
            &title
        };
        let status = clean(&item.status);
        out.push(if status.is_empty() || status == "not given" {
            format!("{label}: I have {what} on my standup list.")
        } else {
            format!("{label}: I have {what} at {status}.")
        });
    }
    out.extend(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_line_limit_does_not_overflow() {
        let format = Format {
            max_lines: Some(u64::MAX),
            ..Format::default()
        };
        assert!(differences(&format, "one\ntwo").is_empty());
    }
}
