//! Read the plain HTML job news report written by the job-hunt skill.

use crate::search::{day_number, Io, J};
use regex::Regex;
use std::sync::LazyLock;

// Consume full tags so the '>' inside a quoted attribute is not a tag end.
// Pages outside the report format go through Python's full HTML parser.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"^<(/?)([A-Za-z][A-Za-z0-9:-]*)"#,
        r#"((?:[ \t\r\n]+[A-Za-z_:][-A-Za-z0-9_:.]*"#,
        r#"(?:[ \t\r\n]*=[ \t\r\n]*(?:"[^"]*"|'[^']*'|[^ "'=<>`/ \t\r\n]+))?)*[ \t\r\n]*)(/?)>"#,
    ))
    .unwrap()
});

pub(super) struct News {
    pub age: i64,
    pub json: J,
}

pub(super) fn read(source: &Io, today: i64) -> Option<Option<News>> {
    let folder = source.root.join("out/reports");
    if !folder.is_dir() {
        return Some(None);
    }
    let mut newest = None;
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let Some(stamp) = name
            .to_str()?
            .strip_prefix("job-trends-")
            .and_then(|name| name.strip_suffix(".html"))
        else {
            continue;
        };
        if !stamp.starts_with("0000") && crate::when::date(stamp).is_ok() {
            let day = day_number(stamp)?;
            newest = newest.max(Some((day, entry.path())));
        }
    }
    let Some((day, page)) = newest else {
        return Some(None);
    };
    let text = source.store().read_text(&page, Some(""), false).ok()??;
    let end = text
        .char_indices()
        .nth(2_000_000)
        .map_or(text.len(), |(i, _)| i);
    let (title, sections) = sections(&text[..end])?;
    let age = today - day;
    Some(Some(News {
        age,
        json: J::map(vec![
            ("date", J::Str(crate::search::civil(day))),
            ("days_old", J::Int(age)),
            ("title", J::Str(title)),
            ("sections", J::List(sections)),
            (
                "file",
                J::Str(format!("out/reports/{}", page.file_name()?.to_str()?)),
            ),
        ]),
    }))
}

fn sections(mut html: &str) -> Option<(String, Vec<J>)> {
    let mut title = String::new();
    let mut sections: Vec<(String, Vec<J>)> = Vec::new();
    let mut active = None;
    let mut buffer = String::new();
    while !html.is_empty() {
        if let Some(comment) = html.strip_prefix("<!--") {
            html = comment.split_once("-->")?.1;
            continue;
        }
        if let Some(doctype) = html
            .get(..15)
            .filter(|s| s.eq_ignore_ascii_case("<!doctype html>"))
        {
            html = &html[doctype.len()..];
            continue;
        }
        if html.starts_with('<') {
            let tag = TAG.captures(html)?;
            let name = tag.get(2)?.as_str().to_ascii_lowercase();
            if matches!(name.as_str(), "script" | "style") {
                return None;
            }
            let closing = tag.get(1)?.as_str() == "/";
            let empty = tag.get(4)?.as_str() == "/";
            if !closing
                && active.is_none()
                && matches!(name.as_str(), "title" | "h1" | "h2" | "li" | "p")
            {
                active = Some(name.clone());
            }
            if (closing || empty) && active.as_ref() == Some(&name) {
                active = None;
                let value: String = buffer
                    .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
                    .filter(|word| !word.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(240)
                    .collect();
                buffer.clear();
                if !value.is_empty() {
                    match name.as_str() {
                        "title" | "h1" if title.is_empty() => title = value,
                        "h2" => sections.push((value, Vec::new())),
                        "li" | "p" => {
                            if let Some((_, items)) =
                                sections.last_mut().filter(|(_, items)| items.len() < 3)
                            {
                                items.push(J::Str(value));
                            }
                        }
                        _ => {}
                    }
                }
            }
            html = &html[tag.get(0)?.end()..];
        } else {
            let end = html.find('<').unwrap_or(html.len());
            if active.is_some() {
                append_text(&html[..end], &mut buffer)?;
            }
            html = &html[end..];
        }
    }
    if title.is_empty() {
        title = "Job news".into();
    }
    let sections = sections
        .into_iter()
        .take(8)
        .map(|(heading, items)| {
            J::map(vec![
                ("heading", J::Str(heading)),
                ("items", J::List(items)),
            ])
        })
        .collect();
    Some((title, sections))
}

fn append_text(mut text: &str, out: &mut String) -> Option<()> {
    while let Some(index) = text.find('&') {
        out.push_str(&text[..index]);
        let (entity, rest) = text[index + 1..].split_once(';')?;
        out.push(match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "nbsp" => ' ',
            _ => return None,
        });
        text = rest;
    }
    out.push_str(text);
    Some(())
}
