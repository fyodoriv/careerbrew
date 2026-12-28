//! The PM update's machine checks from `day/log.py`: `content_checks`
//! (issue #226) and `unlinked_refs` (issue #227).
//!
//! No state: every call reads only its arguments.
use crate::pm_text::{is_draft, plain, Ticket, DRAFT_PREFIX};
use crate::{casefold_full, field, splitlines, strip, text, words};
use careerbrew_career::py::{self, Re};
use serde_json::Value;
use std::collections::BTreeSet;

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

/// Words that name no object of work (#44).
const FILLER: &[&str] = &[
    "a",
    "and",
    "as",
    "continue",
    "do",
    "doing",
    "finish",
    "follow",
    "followup",
    "i",
    "it",
    "keep",
    "make",
    "misc",
    "more",
    "of",
    "on",
    "ongoing",
    "other",
    "progress",
    "remaining",
    "rest",
    "same",
    "some",
    "stuff",
    "tasks",
    "tbd",
    "the",
    "things",
    "this",
    "that",
    "to",
    "today",
    "up",
    "various",
    "will",
    "with",
    "work",
    "working",
    "wrap",
];

/// True when a Tomorrow item is filler words only.
fn vague(item: &str) -> bool {
    let item = casefold_full(&Re::new(r"\bin draft[.!]?\s*$", true).sub(item, ""));
    let item = match item.split_once(": ") {
        Some((_, tail)) => tail,
        None => &item,
    };
    let mut words = item
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .peekable();
    words.peek().is_some() && words.all(|word| FILLER.contains(&word))
}

/// Verbs that only say the result went somewhere (#53).
const SHARE: &[&str] = &["shared", "posted", "sent", "published"];
/// After one of these, a word is an adjective, not the line's action.
const DETERMINERS: &[&str] = &[
    "the", "a", "an", "my", "our", "its", "this", "that", "these", "those", "another",
];
/// Past forms without `ed` that name work.
const PAST: &[&str] = &[
    "built", "found", "wrote", "made", "cut", "ran", "led", "set", "got", "drew", "took", "gave",
    "put", "split", "broke", "began", "chose", "sped", "kept", "held", "met", "taught", "rewrote",
    "rebuilt", "won", "drove", "grew", "brought",
];

/// True when the line's only action is that something was shared, posted or
/// sent (#53). It stays silent on any other verb that may name work.
fn shared_only(line: &str) -> bool {
    let body = strip(py::strip_chars(line, " -*•◦·"));
    let body = match body.split_once(':') {
        Some((label, tail))
            if label.chars().count() <= 40
                && !casefold_full(label)
                    .split_whitespace()
                    .any(|word| SHARE.contains(&word)) =>
        {
            tail
        }
        _ => body,
    };
    let head = Re::new(r";\s*(?:next|overdue|impact):", true)
        .span(body)
        .map_or_else(
            || body.to_owned(),
            |(at, _)| body.chars().take(at).collect(),
        );
    let head = casefold_full(&Re::new(WEB, false).sub(&head, ""));
    let head = Re::new(r"\bin draft[.!]?\s*$", true).sub(&head, "");
    let head = strip(&head).trim_end_matches(['.', '!', ' ']);
    let tokens = head
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let other_work = tokens.iter().enumerate().any(|(at, word)| {
        let verb = PAST.contains(word)
            || (word.len() > 3 && word.ends_with("ed") && !SHARE.contains(word));
        let adjective = at > 0 && DETERMINERS.contains(&tokens[at - 1]);
        let during = at > 0
            && word.ends_with("ing")
            && ["after", "before", "by", "while", "and", "then"].contains(&tokens[at - 1]);
        during || (verb && !adjective)
    });
    if other_work {
        return false;
    }
    let mut lead = tokens
        .iter()
        .skip_while(|word| ["i", "have", "also"].contains(word));
    if lead.next().is_some_and(|word| SHARE.contains(word)) {
        let object = lead.find(|word| !SHARE.contains(word) && !["and", "out"].contains(word));
        return object.is_none_or(|word| {
            DETERMINERS.contains(word)
                || ["it", "them", "with", "to", "in"].contains(word)
                || word.starts_with(|c: char| c.is_ascii_digit())
        });
    }
    Re::new(
        r"\b(?:shared|posted|published)(?:$| (?:with|in|on|to|for) [^,;]*$)|\bsent for review\b",
        false,
    )
    .search(head)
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
        "shared-only" => "lead with the work itself; put sharing last",
        "vague-tomorrow" => "name the thing you will work on and its next step",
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
        if shared_only(line) {
            rules.push("shared-only");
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
        if next_items(line).iter().any(|item| vague(item)) {
            rules.push("vague-tomorrow");
        }
        out.extend(rules.into_iter().map(|rule| Check {
            rule,
            line: line.to_owned(),
            fix: fix(rule),
        }));
    }
    out.extend(
        crate::promises::bullets(value)
            .into_iter()
            .filter(|item| vague(item))
            .map(|line| Check {
                rule: "vague-tomorrow",
                line,
                fix: fix("vague-tomorrow"),
            }),
    );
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

/// Count the lines with unlinked references when no projects are ranked.
pub fn unlinked_refs(text: &str) -> usize {
    unlinked_lines(text, &[]).len()
}

/// The displayed lines with unlinked references, using the effective ranking.
pub fn unlinked_lines(text: &str, ranked: &[Value]) -> Vec<String> {
    let urls = Re::new(WEB, false).find_iter(text);
    let links = urls.iter().map(|(url, _)| url.as_str()).collect::<Vec<_>>();
    let ticket = Ticket::new(ranked, &links);
    let linked = Re::new(
        r"\[[^\]\n]*\]\([^)\s]*\)|<(?:https?://|mailto:|[#@!])[^>\n]*>|https?://\S+",
        false,
    );
    let pr = Re::new(r"(?<![\w&/#])#\d+\b", false);
    splitlines(text)
        .into_iter()
        .filter_map(|line| {
            let bare = linked.sub(&line, " ");
            (pr.search(&bare) || ticket.search(&bare)).then(|| strip(&line).to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_only_says_it_was_shared_gets_a_hint() {
        for line in [
            "Shared the design doc with the team",
            "billing: posted the RFC in the channel.",
            "- I sent the weekly summary to the leads",
            "search: published the dashboard",
            "cache: design note shared with the team",
            "Posted and shared the updated plan; next: retries. In draft",
            "onboarding: rollout plan sent for review",
            "Shared https://example.com/doc",
        ] {
            assert_eq!(content_checks(line), ["shared-only"], "{line}");
        }
        for line in [
            "billing: fixed the export and shared the notes",
            "Shared the notes after testing the fix",
            "Shared the proposal and won approval",
            "Posted the RFC, merged the parser change",
            "Built the retry queue and posted the results",
            "Found the leak, wrote it up, shared it with the team",
            "cache: shared state no longer leaks between requests",
            "search: moved both pages to the shared config",
            "Published pages load without a flash",
            "billing: export (1 PR); next: share the notes",
            "Sent mail is now retried once",
            "Reviewed the plan that was shared with the team",
            "ledger: posted entries now balance",
        ] {
            assert!(content_checks(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn a_tomorrow_item_without_an_object_gets_a_hint() {
        for text in [
            "billing: export (1 PR); next: continue the work.",
            "billing: next: more of the same",
            "Today\n- billing: fixed the export\nTomorrow\n- keep working on it",
            "Tomorrow:\n- billing: follow up",
        ] {
            assert_eq!(content_checks(text), ["vague-tomorrow"], "{text}");
        }
        for text in [
            "billing: export (1 PR); next: retries.",
            "billing: next: finish the export retries",
            "search: next: rank tests and 2 more",
            "cache: next: follow up on the eviction bug",
            "docs: next: wrap up the setup guide. In draft",
            "Tomorrow\n- billing: add retries to the export",
            "Tomorrow\n- more tests for the parser",
            "Tomorrow\n- continue the login migration",
            "Today\n- keep working on it",
            "ledger: close the books (1 ticket).",
            "Other: 3 meetings.",
        ] {
            assert!(content_checks(text).is_empty(), "{text}");
        }
    }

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
