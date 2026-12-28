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
        // An unquoted value runs to a space or `>`, as in `html.parser`.
        r#"(?:[ \t\r\n]*=[ \t\r\n]*(?:"[^"]*"|'[^']*'|[^"'>\s\x1c-\x1f][^>\s\x1c-\x1f]*))?)*[ \t\r\n]*)(/?)>"#,
    ))
    .unwrap()
});

pub(super) struct News {
    pub age: i64,
    pub json: J,
}

pub(super) fn read(source: &Io, today: i64, terms: &[String]) -> Option<Option<News>> {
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
    let (title, sections) = sections(&text[..end], terms)?;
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

fn sections(mut html: &str, terms: &[String]) -> Option<(String, Vec<J>)> {
    let mut title = String::new();
    let mut sections: Vec<(String, Vec<J>)> = Vec::new();
    let mut active = None;
    let mut buffer = String::new();
    while !html.is_empty() {
        if let Some(comment) = html.strip_prefix("<!--") {
            // Without its end Python reads no more of the page.
            let Some(rest) = after_comment(comment) else {
                break;
            };
            html = rest;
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
                    .join(" ");
                let value = careerbrew_policy::outputs::cut(&value, 240, terms);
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
            let content = content(&name);
            if closing || content == Content::Markup {
                continue;
            }
            if empty {
                continue;
            }
            // Without its end tag Python reads no more of the page.
            let Some(end) = end_tag(html, &name).filter(|_| content != Content::Rest) else {
                break;
            };
            if active.is_some() {
                match content {
                    Content::Text => unescape(&html[..end], &mut buffer)?,
                    Content::Raw => buffer.push_str(&html[..end]),
                    _ => {}
                }
            }
            html = &html[end..];
        } else {
            let end = html.find('<').unwrap_or(html.len());
            if active.is_some() {
                unescape(&html[..end], &mut buffer)?;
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

/// What follows a comment, as `html.parser` finds its end: the first `-->` or
/// `--!>`, and only without one a `>` or `->` right after `<!--`.
fn after_comment(comment: &str) -> Option<&str> {
    ["-->", "--!>"]
        .iter()
        .filter_map(|end| comment.find(end).map(|at| at + end.len()))
        .min()
        .map(|at| &comment[at..])
        .or_else(|| comment.strip_prefix('>'))
        .or_else(|| comment.strip_prefix("->"))
}

/// How `html.parser` reads what follows a start tag.
#[derive(Clone, Copy, PartialEq)]
enum Content {
    Markup,
    /// Script and style text, which the news omits.
    Hidden,
    /// Text kept as written.
    Raw,
    /// Text with its character references decoded.
    Text,
    /// Everything after `<plaintext>`.
    Rest,
}

fn content(name: &str) -> Content {
    match name {
        "script" | "style" => Content::Hidden,
        "xmp" | "iframe" | "noembed" | "noframes" => Content::Raw,
        "title" | "textarea" => Content::Text,
        "plaintext" => Content::Rest,
        _ => Content::Markup,
    }
}

/// Where `</name` ends the text of an element.
fn end_tag(html: &str, name: &str) -> Option<usize> {
    html.match_indices("</").map(|(at, _)| at).find(|at| {
        let rest = &html.as_bytes()[at + 2..];
        rest.len() > name.len()
            && rest[..name.len()].eq_ignore_ascii_case(name.as_bytes())
            && b"\t\n\r\x0c />".contains(&rest[name.len()])
    })
}

/// Python's `html.unescape`.
fn unescape(mut text: &str, out: &mut String) -> Option<()> {
    while let Some(index) = text.find('&') {
        out.push_str(&text[..index]);
        text = &text[index + 1..];
        let used = match text.strip_prefix('#') {
            Some(number) => numeric(number, out)?.map_or(0, |used| used + 1),
            None => named(text, out),
        };
        if used == 0 {
            out.push('&');
        }
        text = &text[used..];
    }
    out.push_str(text);
    Some(())
}

/// The bytes read after `&#`, or None inside for no reference. None outside
/// for a number Python's `int` refuses.
fn numeric(text: &str, out: &mut String) -> Option<Option<usize>> {
    let (radix, start) = match text.as_bytes().first() {
        Some(b'x' | b'X') => (16, 1),
        _ => (10, 0),
    };
    let digits = text[start..]
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(text.len() - start);
    if digits == 0 {
        return Some(None);
    }
    if radix == 10 && digits > 4300 {
        return None;
    }
    let number = text[start..start + digits]
        .chars()
        .filter_map(|c| c.to_digit(radix))
        .fold(0_u32, |all, digit| {
            all.saturating_mul(radix).saturating_add(digit)
        });
    // The Windows-1252 characters Python gives 0x80 to 0x9F.
    const C1: &str = "\u{20ac}\u{81}\u{201a}\u{192}\u{201e}\u{2026}\u{2020}\u{2021}\
\u{2c6}\u{2030}\u{160}\u{2039}\u{152}\u{8d}\u{17d}\u{8f}\u{90}\u{2018}\u{2019}\u{201c}\
\u{201d}\u{2022}\u{2013}\u{2014}\u{2dc}\u{2122}\u{161}\u{203a}\u{153}\u{9d}\u{17e}\u{178}";
    match number {
        0 => out.push('\u{fffd}'),
        0x0d => out.push('\r'),
        0x80..=0x9f => out.extend(C1.chars().nth(number as usize - 0x80)),
        1..=8 | 0x0b | 0x0e..=0x1f | 0x7f | 0xfdd0..=0xfdef => {}
        _ if number <= 0x10ffff && number & 0xfffe == 0xfffe => {}
        _ => out.push(char::from_u32(number).unwrap_or('\u{fffd}')),
    }
    let end = start + digits;
    Some(Some(end + usize::from(text[end..].starts_with(';'))))
}

/// The bytes read after `&` as a name.
fn named(text: &str, out: &mut String) -> usize {
    let mut end = text
        .char_indices()
        .take(32)
        .take_while(|(_, c)| !"\t\n\x0c <&#;".contains(*c))
        .last()
        .map_or(0, |(at, c)| at + c.len_utf8());
    if end == 0 {
        return 0;
    }
    end += usize::from(text[end..].starts_with(';'));
    let name = &text[..end];
    let entity = |name: &str| {
        let key = format!("&{name}");
        let found = htmlize::ENTITIES.get(key.as_bytes())?;
        std::str::from_utf8(found).ok()
    };
    // The whole name, else its longest known start of two characters or more.
    let starts: Vec<usize> = name.char_indices().skip(2).map(|(at, _)| at).collect();
    let known = entity(name).map(|value| (value, end)).or_else(|| {
        starts
            .iter()
            .rev()
            .find_map(|&at| Some((entity(&name[..at])?, at)))
    });
    match known {
        Some((value, at)) => {
            out.push_str(value);
            out.push_str(&name[at..]);
        }
        None => {
            out.push('&');
            out.push_str(name);
        }
    }
    end
}
