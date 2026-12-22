//! The leaf parts of `GET /api/daylog` (#1073): `day/log.py` `render` and
//! `history`. No state: each call reads only its arguments and the files
//! under `root`.
use std::path::Path;

/// The fields of Python's day dict that `render` reads.
#[derive(Debug, Default)]
pub struct LogDay {
    pub day: String,
    pub tomorrow: String,
    /// Groups in Python's dict order; an empty group prints nothing.
    pub done: Vec<(String, Vec<String>)>,
    pub planned: Vec<String>,
    pub today_holds: bool,
    pub blockers: Vec<String>,
    pub risks: Vec<String>,
    pub questions: Vec<String>,
    pub advice: Vec<String>,
    pub housekeeping: Vec<String>,
}

fn bullets(rows: &[String]) -> impl Iterator<Item = String> + '_ {
    rows.iter().map(|row| format!("- {row}"))
}

/// A headed list with a blank line after it, or nothing for no rows.
fn section(lines: &mut Vec<String>, title: &str, rows: &[String]) {
    if rows.is_empty() {
        return;
    }
    lines.extend([format!("## {title}"), String::new()]);
    lines.extend(bullets(rows));
    lines.push(String::new());
}

/// `render(d)`: the day log as Markdown.
pub fn render(d: &LogDay) -> String {
    let mut lines = vec![
        format!("# Work log {}", d.day),
        String::new(),
        "## Done today".into(),
        String::new(),
    ];
    let mut any_done = false;
    for (group, items) in &d.done {
        if items.is_empty() {
            continue;
        }
        any_done = true;
        lines.push(format!("**{group}**"));
        lines.extend(bullets(items));
        lines.push(String::new());
    }
    if !any_done {
        lines.extend([
            "- Nothing recorded yet. Add what tools miss: `careerbrew work note \"...\"`.".into(),
            String::new(),
        ]);
    }
    lines.extend([format!("## Plan for {}", d.tomorrow), String::new()]);
    if !d.planned.is_empty() {
        lines.extend(bullets(&d.planned));
    } else if d.today_holds {
        lines.push(format!(
            "- Nothing left for {}: today's plan holds every open task.",
            d.tomorrow
        ));
    } else {
        lines.push("- No task fits yet: add one with `careerbrew work task`.".into());
    }
    lines.push(String::new());
    section(&mut lines, "Blockers", &d.blockers);
    section(&mut lines, "Risks", &d.risks);
    section(&mut lines, "Open questions for me", &d.questions);
    section(&mut lines, "Focus", &d.advice);
    section(&mut lines, "Housekeeping", &d.housekeeping);
    lines.join("\n")
}

/// `history(limit)`: the days that keep a log, newest first.
pub fn history(root: &Path, limit: usize) -> std::io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(root.join("day")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut days = Vec::new();
    for entry in entries {
        let name = entry?.file_name();
        let day = name
            .to_str()
            .and_then(|n| n.strip_suffix(".md"))
            .and_then(|n| n.strip_prefix("log-"));
        days.extend(day.map(str::to_owned));
    }
    days.sort_unstable_by(|a, b| b.cmp(a));
    days.truncate(limit);
    Ok(days)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    // Both expected texts are the output of Python's `render` for the same day.
    #[test]
    fn an_empty_day_renders_like_python() {
        let day = LogDay {
            day: "2026-11-20".into(),
            tomorrow: "2026-11-23".into(),
            done: vec![("Shipped".into(), Vec::new())],
            ..LogDay::default()
        };
        assert_eq!(
            render(&day),
            "# Work log 2026-11-20\n\n## Done today\n\n- Nothing recorded yet. Add what tools miss: `careerbrew work note \"...\"`.\n\n## Plan for 2026-11-23\n\n- No task fits yet: add one with `careerbrew work task`.\n"
        );
    }

    #[test]
    fn a_full_day_renders_like_python() {
        let day = LogDay {
            day: "2026-11-20".into(),
            tomorrow: "2026-11-23".into(),
            done: vec![
                ("Shipped".into(), rows(&["guide", "fix"])),
                ("Reviews".into(), Vec::new()),
                ("Meetings".into(), rows(&["sync"])),
            ],
            today_holds: true,
            blockers: rows(&["b"]),
            risks: rows(&["r"]),
            questions: rows(&["q"]),
            advice: rows(&["a"]),
            housekeeping: rows(&["h"]),
            ..LogDay::default()
        };
        assert_eq!(
            render(&day),
            "# Work log 2026-11-20\n\n## Done today\n\n**Shipped**\n- guide\n- fix\n\n**Meetings**\n- sync\n\n## Plan for 2026-11-23\n\n- Nothing left for 2026-11-23: today's plan holds every open task.\n\n## Blockers\n\n- b\n\n## Risks\n\n- r\n\n## Open questions for me\n\n- q\n\n## Focus\n\n- a\n\n## Housekeeping\n\n- h\n"
        );
    }

    #[test]
    fn history_lists_the_kept_logs_newest_first() {
        let root = std::env::temp_dir().join(format!("careerbrew-history-{}", std::process::id()));
        assert!(history(&root, 60).unwrap().is_empty());
        std::fs::create_dir_all(root.join("day")).unwrap();
        for name in [
            "log-2026-11-18.md",
            "log-2026-11-20.md",
            "pm-2026-11-19.md",
            "log-x.txt",
        ] {
            std::fs::write(root.join("day").join(name), "").unwrap();
        }
        assert_eq!(
            history(&root, 60).unwrap(),
            rows(&["2026-11-20", "2026-11-18"])
        );
        assert_eq!(history(&root, 1).unwrap(), rows(&["2026-11-20"]));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
