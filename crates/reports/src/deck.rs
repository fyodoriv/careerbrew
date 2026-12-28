//! The parts a meeting deck must have (issue 13), for the
//! `careerbrew-meeting-deck` skill's template and each deck made from it.
//! It checks that the parts are there, not that a number is true.

use regex::Regex;
use std::collections::HashSet;

/// Page parts: the name to report, and text the page must hold.
const PAGE: &[(&str, &str)] = &[
    ("16:9 slides", "aspect-ratio: 16 / 9"),
    ("sizes in container units", "cqw"),
    ("a phone layout", "@media (max-width"),
    ("reduced-motion support", "prefers-reduced-motion"),
    ("the right-arrow key", "\"ArrowRight\""),
    ("the left-arrow key", "\"ArrowLeft\""),
    ("the Esc key", "\"Escape\""),
    ("the N key for notes", "=== \"n\""),
    ("a Back button", "id=\"back\""),
    ("a Next button", "id=\"next\""),
    ("a Notes button", "id=\"notes\""),
    ("an Exit button", "id=\"exit\""),
    ("a background theme token", "--bg:"),
    ("a green status token", "--status-green:"),
    ("a yellow status token", "--status-yellow:"),
    ("a red status token", "--status-red:"),
];

/// Text that loads a second file: the deck is one page.
const OUTSIDE: &[&str] = &[
    "<script src",
    "<link ",
    "<iframe",
    "src=\"http",
    "@import",
    "url(http",
];

const REVIEW: &[&str] = &["Assumptions I made", "Open items for you"];

fn visible(html: &str) -> String {
    let mut inside = false;
    let text: String = html
        .chars()
        .filter(|c| match c {
            '<' => {
                inside = true;
                false
            }
            '>' => {
                inside = false;
                false
            }
            _ => !inside,
        })
        .collect();
    text.trim().to_owned()
}

/// The text between the first `open` and the next `close`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = &text[text.find(open)? + open.len()..];
    Some(&rest[..rest.find(close)?])
}

/// One line for each missing part. An empty list is a complete deck.
pub fn problems(html: &str) -> Vec<String> {
    let mut found: Vec<String> = PAGE
        .iter()
        .filter(|(_, text)| !html.contains(text))
        .map(|(name, _)| format!("page: needs {name}"))
        .collect();
    found.extend(
        OUTSIDE
            .iter()
            .filter(|text| html.contains(*text))
            .map(|text| format!("page: loads a second file ({text})")),
    );
    slides(html, &mut found);
    review(html, &mut found);
    found
}

fn slides(html: &str, found: &mut Vec<String>) {
    let footer = Regex::new(r"Draft for review · (\d{4}-\d{2}-\d{2})").expect("a fixed pattern");
    let toc = between(html, "<nav id=\"toc\"", "</nav>").unwrap_or_default();
    let slides: Vec<&str> = html
        .split("<section class=\"slide")
        .skip(1)
        .map(|part| part.split("</section>").next().unwrap_or(part))
        .collect();
    if slides.len() < 2 || !slides[0].starts_with(" title\"") {
        found.push("deck: needs a title slide and at least one content slide".into());
    }
    let total = slides.len();
    let mut date = None;
    let mut ids = HashSet::new();
    for (index, slide) in slides.iter().enumerate() {
        let number = index + 1;
        let mut need = |ok: bool, what: &str| {
            if !ok {
                found.push(format!("slide {number}: {what}"));
            }
        };
        let id = between(slide, "id=\"", "\"").unwrap_or_default();
        need(
            !id.is_empty() && toc.contains(&format!("href=\"#{id}\"")),
            "needs a table-of-contents link to its id",
        );
        need(
            id.is_empty() || ids.insert(id),
            "has the same id as a slide before it",
        );
        need(
            between(slide, "<aside class=\"notes\">", "</aside>").is_some(),
            "needs a speaker notes block",
        );
        if slide.starts_with(" title\"") {
            continue;
        }
        need(
            between(slide, "class=\"eyebrow\">", "</p>").is_some_and(|t| !visible(t).is_empty()),
            "needs an eyebrow (deck name · team)",
        );
        let title = visible(between(slide, "<h2>", "</h2>").unwrap_or_default());
        need(
            title.ends_with('.')
                && !title.contains(". ")
                && title.chars().any(|c| c.is_ascii_digit()),
            "needs an action title: one sentence with its numbers, ending with a full stop",
        );
        let foot = between(slide, "<footer>", "</footer>").unwrap_or_default();
        match footer.captures(foot) {
            Some(captures) => {
                let this = captures[1].to_owned();
                need(
                    *date.get_or_insert_with(|| this.clone()) == this,
                    "has a different data date from the slides before it",
                );
            }
            None => need(false, "needs a footer \"Draft for review · YYYY-MM-DD\""),
        }
        need(
            foot.contains(&format!(">{number} / {total}<")),
            "needs its place \"n / N\" in the footer",
        );
    }
}

fn review(html: &str, found: &mut Vec<String>) {
    let panel = between(html, "<section id=\"review\">", "</section>").unwrap_or_default();
    for heading in REVIEW {
        let filled = between(panel, &format!("{heading}</h3>"), "</ul>")
            .and_then(|list| between(list, "<li>", "</li>"))
            .is_some_and(|item| !visible(item).is_empty());
        if !filled {
            found.push(format!(
                "review panel: needs \"{heading}\" with at least one line (say when there is none)"
            ));
        }
    }
}
