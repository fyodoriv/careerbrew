//! The PM update's machine checks from `day/log.py`: `content_checks`
//! (issue #226) and `unlinked_refs` (issue #227), for `day send`.
//!
//! This port serves a day with no done rows (no results file): then the
//! `draft-state` and `next-done` rules never fire, and a number claim is
//! never backed by a source title. It also serves only text that
//! `plain_text` accepts, so Python's Unicode classes (`\w`, `\s`, `\d`,
//! `re.I` case folding, `splitlines`) read it as these ASCII rules do.
//! No state: every call reads only its arguments.
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static pattern")
}

static URL: LazyLock<Regex> = LazyLock::new(|| re(r"https?://\S+"));
static ESTIMATE: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?i)\bETA\b|\bestimat(?:e[sd]?|ion)\b|\b(?:will|should|would|might|may) take\b",
        r"|~\s*\d+(?:\.\d+)?\s*(?:h|d|w)\b",
        r"|\b\d+(?:\.\d+)?\s*(?:h|hrs?|hours?|d|days?|w|wks?|weeks?|sprints?)\s+(?:left|to go|remaining|more)\b"
    ))
});
static CLAIM: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\b\d+(?:\.\d+)?\s*(?:%|x\b|times (?:faster|fewer|less|more|smaller|bigger)\b)")
});
static NO_ACTION: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?i)\A(?:",
        r"(?:(?:status(?: check)?|checked (?:the )?(?:tickets|issues|queue|asks|tracker))\s*[:;,–-]\s*)?",
        r"(?:(?:all\s+)?(?:tickets|issues|asks)\s+(?:are\s+)?(?:closed|resolved|handled)[,;:–-]?\s*)?",
        r"(?:no action (?:is )?(?:needed|required)|nothing to do)(?: from (?:the )?(?:owner|user|customer|team)| from you)?[.!]?",
        r")\z"
    ))
});
static COMMIT_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\A(?:feat|fix|docs|chore|refactor|test|perf|build|ci|style|revert)(?:\([^)]*\))?!?\z")
});
static WORDISH: LazyLock<Regex> = LazyLock::new(|| re(r"\A[\w.-]+\z"));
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

/// Python `str.strip()` for a `plain_text` line.
fn strip(text: &str) -> &str {
    text.trim_matches(|c| c == ' ' || c == '\t' || c == '\n')
}

/// `_no_action(text, labeled=True)`.
fn no_action(text: &str) -> bool {
    let cut = URL.replace_all(text, "");
    let plain = strip(&cut);
    let body = match plain.split_once(':') {
        Some((prefix, tail)) if WORDISH.is_match(prefix) && !COMMIT_PREFIX.is_match(prefix) => {
            strip(tail)
        }
        _ => plain,
    };
    NO_ACTION.is_match(body)
}

/// `content_checks(text, d)` for a day with no done rows: one rule name
/// per broken rule, line by line, in Python's order.
pub fn content_checks(text: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = strip(raw);
        if line.is_empty() {
            continue;
        }
        if no_action(line) {
            out.push("no-action");
        }
        if ESTIMATE.is_match(&URL.replace_all(line, " ")) {
            out.push("time-estimate");
        }
        // With no done row the sources are empty, so every claim lacks one.
        if !URL.is_match(line) && CLAIM.is_match(line) {
            out.push("number-without-evidence");
        }
    }
    out
}

/// Python's `\w` for a `plain_text` character.
fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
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
    let linked: BTreeSet<String> = URL
        .find_iter(text)
        .flat_map(|url| {
            TRACKER
                .captures_iter(url.as_str())
                .map(|m| m[1].to_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    text.lines()
        .filter(|line| {
            let bare = LINKED.replace_all(line, " ");
            pr_ref(&bare)
                || TICKET.captures_iter(&bare).any(|m| {
                    let prefix = &m[1];
                    !STANDARDS.contains(&prefix) || linked.contains(prefix)
                })
        })
        .count()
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
