//! The PM update's machine checks from `day/log.py`: `content_checks`
//! (issue #226) and `unlinked_refs` (issue #227).
//!
//! `content_checks_for` reads any text with Python's `re` rules.
//! `content_checks` and `unlinked_refs` serve `day send` for a day with no
//! done rows. `unlinked_refs` uses ASCII rules: it is right only for text
//! that `plain_text` accepts.
//! No state: every call reads only its arguments.
use crate::pm_text::{is_draft, plain, Ticket, DRAFT_PREFIX};
use crate::{casefold_full, field, splitlines, strip, text, words};
use careerbrew_career::py::{self, Re};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static pattern")
}

static URL: LazyLock<Regex> = LazyLock::new(|| re(r"https?://\S+"));
static LINKED: LazyLock<Regex> = LazyLock::new(|| {
    re(r"\[[^\]\n]*\]\([^)\s]*\)|<(?:https?://|mailto:|[#@!])[^>\n]*>|https?://\S+")
});
static TICKET: LazyLock<Regex> = LazyLock::new(|| re(r"\b([A-Z][A-Z0-9]+)-\d+\b"));
static TRACKER: LazyLock<Regex> = LazyLock::new(|| re(r"/browse/([A-Z][A-Z0-9]+)-\d+\b"));

/// `project_priority.STANDARDS`: key-shaped words that are never keys when
/// no ranked project names a ticket project.
const STANDARDS: &[&str] = &[
    "AES", "ANSI", "CVE", "CWE", "ECMA", "IEC", "IEEE", "ISO", "PEP", "RFC", "RSA", "SHA", "TLS",
    "UCS", "UTF",
];

/// The non-ASCII marks a served text may hold: none is a word, digit,
/// space or line break in either language, and none has a case.
const MARKS: &[char] = &['…', '—', '–', '‘', '’', '“', '”', '•', '◦', '·', '→'];

/// True when the regex rules here read `text` as Python's do: printable
/// ASCII, tabs, `\n` line ends, and the marks in `MARKS`.
pub fn plain_text(text: &str) -> bool {
    text.chars()
        .all(|c| (' '..='~').contains(&c) || c == '\n' || c == '\t' || MARKS.contains(&c))
}

/// `_URL`.
const WEB: &str = r"https?://\S+";

/// `re.fullmatch` with `re.I` for a pattern anchored with `^` and `$`.
fn full(pattern: &str, value: &str) -> bool {
    !value.ends_with('\n') && Re::new(pattern, true).search(value)
}

/// `_no_action(text, labeled)`: a status check that found nothing to do.
pub fn no_action(value: &str, labeled: bool) -> bool {
    let cut = Re::new(WEB, false).sub(value, "");
    let plain = strip(&cut);
    let body = match plain.split_once(':') {
        Some((prefix, tail))
            if labeled
                && Re::new(r"^[\w.-]+$", false).search(prefix)
                && !prefix.ends_with('\n')
                && !full(
                    r"^(?:feat|fix|docs|chore|refactor|test|perf|build|ci|style|revert)(?:\([^)]*\))?!?$",
                    prefix,
                ) =>
        {
            strip(tail)
        }
        _ => plain,
    };
    full(
        concat!(
            r"^(?:",
            r"(?:(?:status(?: check)?|checked (?:the )?(?:tickets|issues|queue|asks|tracker))\s*[:;,–-]\s*)?",
            r"(?:(?:all\s+)?(?:tickets|issues|asks)\s+(?:are\s+)?(?:closed|resolved|handled)[,;:–-]?\s*)?",
            r"(?:no action (?:is )?(?:needed|required)|nothing to do)(?: from (?:the )?(?:owner|user|customer|team)| from you)?[.!]?",
            r")$"
        ),
        body,
    )
}

/// The items of the line's `next:` part, split on commas and "and":
/// `\bnext:\s*(.+?)(?:;\s*(?:overdue|impact):|$)`. The shared matcher has
/// no lazy repeat, so the end is searched apart.
fn next_items(line: &str) -> Vec<String> {
    let Some((_, start)) = Re::new(r"\bnext:\s*", false).span(line) else {
        return Vec::new();
    };
    let chars = line.chars().collect::<Vec<_>>();
    if start >= chars.len() {
        return Vec::new();
    }
    let rest = chars[start + 1..].iter().collect::<String>();
    let end = Re::new(r";\s*(?:overdue|impact):", false)
        .span(&rest)
        .map_or(chars.len(), |(at, _)| start + 1 + at);
    let group = chars[start..end].iter().collect::<String>();
    Re::new(r",\s*(?:and\s+)?|\s+and\s+", false)
        .split(&group)
        .into_iter()
        .step_by(2)
        .collect()
}

/// One broken content rule.
#[derive(Debug, PartialEq, Eq)]
pub struct Check {
    pub rule: &'static str,
    pub line: String,
    pub fix: &'static str,
}

/// `CHECK_FIX[rule]`.
fn fix(rule: &str) -> &'static str {
    match rule {
        "time-estimate" => "no time estimates: say what is done and what is next",
        "number-without-evidence" => {
            "a big number needs its evidence: add a link, or say it plainly"
        }
        "next-done" => "next lists only work that is not done",
        "no-action" => "drop a status check that found no action or outcome",
        _ => "this source is unfinished: end its line with In draft",
    }
}

/// `content_checks(text, d)`. `done` is `d["done"]` in Python's group order,
/// `done_rows` every row of `d["details"]["done"]`, and `ranked`
/// `project_priority.entries()`.
pub fn content_checks_for(
    value: &str,
    done: &[(String, Vec<String>)],
    done_rows: &[Value],
    ranked: &[Value],
) -> Vec<Check> {
    let ticket = Ticket::new(ranked, &[]);
    let titles = done
        .iter()
        .flat_map(|(_, rows)| rows.iter().map(String::as_str))
        .collect::<Vec<_>>();
    let done_plain = titles
        .iter()
        .map(|t| casefold_full(&plain(t, 200, &ticket)))
        .filter(|p| !p.is_empty())
        .collect::<BTreeSet<_>>();
    let sources = casefold_full(&titles.join(" "));
    let prefix = Re::new(DRAFT_PREFIX, true);
    let drafts = done_rows
        .iter()
        .filter(|row| is_draft(row))
        .map(|row| {
            let title = prefix.sub(&text(field(row, "title")), "");
            let mut project = text(field(row, "project"));
            if project.is_empty() {
                let repo = text(field(row, "repo"));
                project = repo.rsplit('/').next().unwrap_or_default().to_owned();
            }
            (
                casefold_full(&plain(&title, 200, &ticket)),
                casefold_full(&project),
            )
        })
        .collect::<Vec<_>>();
    let web = Re::new(WEB, false);
    let draft_end = Re::new(r"\bin draft[.!]?\s*$", true);
    let estimate = Re::new(
        concat!(
            r"\bETA\b|\bestimat(?:e[sd]?|ion)\b|\b(?:will|should|would|might|may) take\b|~\s*\d+(?:\.\d+)?\s*(?:h|d|w)\b",
            r"|\b\d+(?:\.\d+)?\s*(?:h|hrs?|hours?|d|days?|w|wks?|weeks?|sprints?)\s+(?:left|to go|remaining|more)\b"
        ),
        true,
    );
    let claim = Re::new(
        r"\b\d+(?:\.\d+)?\s*(?:%|x\b|times (?:faster|fewer|less|more|smaller|bigger)\b)",
        true,
    );
    let mut out = Vec::new();
    for raw in splitlines(value) {
        let line = strip(&raw);
        if line.is_empty() {
            continue;
        }
        let mut rules = Vec::new();
        if no_action(line, true) {
            rules.push("no-action");
        }
        let (label, labeled) = match line.split_once(':') {
            Some((label, _)) => (label, true),
            None => (line, false),
        };
        let label = casefold_full(py::strip_chars(label, " -*_"));
        let unfinished = drafts.iter().any(|(title, project)| {
            !title.is_empty()
                && (project.is_empty() || !labeled || *project == label)
                && Re::new(&format!(r"(?<!\w){}(?!\w)", py::escape(title)), true).search(line)
        });
        if unfinished && !draft_end.search(line) {
            rules.push("draft-state");
        }
        if estimate.search(&web.sub(line, " ")) {
            rules.push("time-estimate");
        }
        let unbacked = |found: &str| !sources.contains(&words(&casefold_full(found)).join(" "));
        if !web.search(line) && claim.find_iter(line).iter().any(|(m, _)| unbacked(m)) {
            rules.push("number-without-evidence");
        }
        if next_items(line)
            .iter()
            .any(|item| done_plain.contains(&casefold_full(py::strip_chars(item, " ."))))
        {
            rules.push("next-done");
        }
        out.extend(rules.into_iter().map(|rule| Check {
            rule,
            line: line.to_owned(),
            fix: fix(rule),
        }));
    }
    out
}

/// `content_checks(text, d)` for a day with no done rows: one rule name
/// per broken rule, line by line, in Python's order.
pub fn content_checks(value: &str) -> Vec<&'static str> {
    content_checks_for(value, &[], &[], &[])
        .into_iter()
        .map(|check| check.rule)
        .collect()
}

/// Python's `\w` for a `plain_text` character.
fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// True when a reference could touch a character that is part of a word for
/// Rust's `\b` and not for Python's: a combining mark, a join control or a
/// connector other than `_`. The two then disagree on where a ticket ends.
pub fn reads_marks_apart(text: &str) -> bool {
    static APART: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[[\p{M}\p{Join_Control}\p{Pc}]--_]").expect("fixed pattern"));
    text.chars().any(|c| c.is_ascii_digit()) && APART.is_match(text)
}

/// `_PR_REF.search(bare)`: `(?<![\w&/#])#\d+\b`.
fn pr_ref(bare: &str) -> bool {
    let chars: Vec<char> = bare.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '#' {
            continue;
        }
        if i > 0 && (word(chars[i - 1]) || matches!(chars[i - 1], '&' | '/' | '#')) {
            continue;
        }
        let mut j = i + 1;
        while j < chars.len() && chars[j].is_ascii_digit() {
            j += 1;
        }
        if j > i + 1 && (j == chars.len() || !word(chars[j])) {
            return true;
        }
    }
    false
}

/// `unlinked_refs(text)` with no ranked project: how many lines name a PR
/// number or a ticket key outside a link. A key is any upper-case key but
/// a standard, or a standard a tracker link in the text names.
pub fn unlinked_refs(text: &str) -> usize {
    unlinked_refs_for(text, &BTreeSet::new())
}

/// Count unlinked references with the project's effective ticket prefixes.
pub fn unlinked_refs_for(text: &str, named: &BTreeSet<String>) -> usize {
    unlinked_lines_for(text, named).len()
}

/// The text of each unlinked reference, for an owner-facing diagnostic.
pub fn unlinked_lines_for(text: &str, named: &BTreeSet<String>) -> Vec<String> {
    let linked: BTreeSet<String> = URL
        .find_iter(text)
        .flat_map(|url| {
            TRACKER
                .captures_iter(url.as_str())
                .map(|m| m[1].to_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    crate::splitlines(text)
        .into_iter()
        .filter(|line| {
            let bare = LINKED.replace_all(line, " ");
            pr_ref(&bare)
                || TICKET.captures_iter(&bare).any(|m| {
                    let prefix = &m[1];
                    linked.contains(prefix)
                        || if named.is_empty() {
                            !STANDARDS.contains(&prefix)
                        } else {
                            named.contains(prefix)
                        }
                })
        })
        .map(|line| crate::strip(&line).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_and_refs_read_like_python() {
        assert_eq!(content_checks("Status: no action needed."), ["no-action"]);
        assert_eq!(content_checks("cache: ETA two days"), ["time-estimate"]);
        assert_eq!(
            content_checks("made it 3x faster"),
            ["number-without-evidence"]
        );
        assert!(content_checks("made it 3x faster https://example.com/a").is_empty());
        assert_eq!(unlinked_refs("Fixed #12\n[#13](https://example.com/13)"), 1);
        assert_eq!(unlinked_refs("decode UTF-8 names"), 0);
        assert_eq!(
            unlinked_refs("UTF-8 names https://example.com/browse/UTF-9"),
            1
        );
        assert_eq!(unlinked_refs("see PROJ-12 and a&#12"), 1);
        assert!(!plain_text("café"));
        assert!(plain_text("a … b"));
    }
}
