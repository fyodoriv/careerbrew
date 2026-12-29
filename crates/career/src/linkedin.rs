//! `work/linkedin.py`: a paste-ready LinkedIn Experience block, scrubbed.
//!
//! `build` uses the fallback intro (no model). `compose` takes the model step
//! as a closure (`models.complete` in Python), and `save` writes the block.
//! The plugin policy is the default (`public_metrics` on): installed plugins
//! are a later slice.

use crate::py::{self, take, Re};
use crate::{evidence, py_str, truthy, when, Error, Result};
use careerbrew_policy::{allow, canary, scrub, Rules};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[path = "proof_pack.rs"]
pub mod proof_pack;

pub const LIMIT: usize = 2000;
const TAG_RANK: &[(&str, i64)] = &[
    ("impact", 5),
    ("design", 4),
    ("leadership", 4),
    ("ownership", 3),
    ("delivery", 2),
    ("quality", 2),
    ("collaboration", 1),
    ("communication", 1),
    ("tooling", 1),
];
const VERBS: &[(&str, &str)] = &[
    ("feat", "Shipped"),
    ("perf", "Improved"),
    ("fix", "Fixed"),
    ("refactor", "Reworked"),
    ("docs", "Documented"),
    ("test", "Hardened"),
    ("ci", "Automated"),
];
const PAST: &[(&str, &str)] = &[
    ("add", "Added"),
    ("build", "Built"),
    ("create", "Created"),
    ("cut", "Cut"),
    ("design", "Designed"),
    ("fix", "Fixed"),
    ("implement", "Implemented"),
    ("improve", "Improved"),
    ("launch", "Launched"),
    ("lead", "Led"),
    ("migrate", "Migrated"),
    ("move", "Moved"),
    ("reduce", "Reduced"),
    ("refactor", "Refactored"),
    ("remove", "Removed"),
    ("ship", "Shipped"),
    ("speed", "Sped"),
    ("support", "Supported"),
    ("write", "Wrote"),
    ("automate", "Automated"),
    ("replace", "Replaced"),
];

fn ticket() -> Re {
    Re::new(r"\b[A-Z][A-Z0-9]{1,9}-\d+\b:?\s*", false)
}

fn prefix() -> Re {
    Re::new(
        r"^(feat|fix|perf|refactor|docs|test|ci|chore|style)(\([^)]*\))?!?:\s*",
        true,
    )
}

fn number() -> Re {
    Re::new(
        r"(\$\s?\d[\d,.]*\s?[kmb]?(?!\w)|\d[\d,.]*\s?(%|x|ms|s|hours?|minutes?|days?|weeks?|k|m)(?!\w))",
        true,
    )
}

/// `_WORDS`: number words, for `public_metrics: false` (#787).
const WORDS: &str = "zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety|hundreds?|thousands?|millions?|billions?|trillions?|dozens?|half";
const UNITS: &str = r"percent|pct|x|times|ms|s|secs?|seconds?|mins?|minutes?|hrs?|hours?|(?:days?|weeks?|months?|years?)(?!\s+over\b)|k|m|bn|dollars?|euros?|pounds?|usd|eur|gbp";
const PREPS: &str = "to|from|by|at|in|into|over|under|across|of|with|within|between|than|per|around|about|for|after|before|on";

const COUNT: &str = "two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety|dozen|hundred";

#[test]
fn plugin_guide_lists_the_public_metrics_number_words() {
    let guide = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/plugins.md"),
    )
    .unwrap();
    for (label, words) in [
        ("Standalone number words", WORDS),
        ("Headcount words", COUNT),
    ] {
        let listed = guide
            .lines()
            .find_map(|line| line.strip_prefix(&format!("- {label} include ")))
            .unwrap();
        let expected = words
            .split('|')
            .map(|word| word.replace("s?", "(s)"))
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(listed, format!("{expected}."));
    }
}

const ROLE: &str = "person|people|member|engineer|developer|designer|manager|analyst|scientist|researcher|tester|writer|strong";

fn headcount() -> String {
    const TENS: &str = "twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety";
    const ONES: &str = "one|two|three|four|five|six|seven|eight|nine";
    let word = format!(r"(?:{COUNT}|(?:{TENS})-(?:{ONES})|(?:{ONES})-hundred)");
    let endpoint = format!(r"(?:{word}|\d+)");
    format!(r"(?:{word}|{endpoint}(?:-to-|[-–]|\s+to\s+){endpoint})")
}

/// `_ANY`: every digit run and number word.
fn any() -> String {
    let count = headcount();
    let joined = format!(r"\b(?:{WORDS})(?:-(?:{WORDS}))*");
    format!(
        r"(?<!-)\b{count}-(?:{ROLE})s?\b(?!-)|\$?[\w.,%+-]*\d[\w.,%+-]*|(?<!no )(?<!-to-){joined}\b(?!-)"
    )
}

fn any_num() -> Re {
    Re::new(&any(), true)
}

fn num_run() -> Re {
    let any = any();
    Re::new(
        &format!(
            r"(?:\b(?:a|an|about|around|nearly|almost|roughly|over|under|some|just)\s+)?(?:{any})(?:\s*%|\s+(?:{any})|\s+(?:{UNITS})\b)*(?:\s+of\b)?"
        ),
        true,
    )
}

fn lead() -> Re {
    Re::new(
        &format!(
            r"^([\s\S]*\S)\s+(?:{PREPS})\s+(?:(?:a|an|the|about|around|nearly|almost|roughly|over|under|just|some)\s+)*$"
        ),
        true,
    )
}

fn dangling() -> Re {
    Re::new(
        &format!(r"(?:\s+(?:{PREPS}|up|and|or|the|a|an))+\s*$"),
        true,
    )
}

/// `_cut_numbers(clause)`: cut at a preposition right before a number,
/// else remove the number and its unit.
fn cut_numbers(clause: &str) -> String {
    let (any_num, num_run, lead) = (any_num(), num_run(), lead());
    let mut clause = clause.to_owned();
    for _ in 0..64 {
        let Some((start, _)) = any_num.span(&clause) else {
            break;
        };
        let cut = match lead.captures(&take(&clause, start)) {
            Some(groups) => groups[0].clone().unwrap_or_default(),
            None => num_run.sub(&clause, " "),
        };
        clause = if cut == clause {
            any_num.sub(&clause, " ")
        } else {
            cut
        };
    }
    let clause = Re::new(r"\s+", false).sub(&any_num.sub(&clause, " "), " ");
    py::strip(&dangling().sub(&clause, "")).to_owned()
}

/// `_no_numbers(text)`: the first clause is cut, a later clause that holds a
/// number is dropped whole.
fn no_numbers(text: &str) -> String {
    // Keep the descriptive suffix of a longer headcount, even after a preposition.
    let count = headcount();
    let prefix = Re::new(
        &format!(r"(?<!-)\b{count}-(?=(?:{ROLE})s?-(?:strong|team)\b(?!-))"),
        true,
    );
    let text = prefix.sub(text, "");
    let parts = Re::new(r"(\s*[.;:]\s+|,\s+|\s+[-–—]\s+)", false).split(&text);
    let any_num = any_num();
    let mut out = String::new();
    for i in (0..parts.len()).step_by(2) {
        if i > 0 && any_num.search(&parts[i]) {
            continue;
        }
        let clause = cut_numbers(&parts[i]);
        if !clause.is_empty() {
            if !out.is_empty() {
                out.push_str(&parts[i - 1]);
            }
            out.push_str(&clause);
        }
    }
    out
}

fn rank_of(tag: &str) -> i64 {
    TAG_RANK
        .iter()
        .find(|(t, _)| *t == tag)
        .map_or(0, |(_, r)| *r)
}

fn privacy(error: allow::PyError) -> Error {
    Error::new(error.class, error.message)
}

/// The private terms the block is scrubbed of, from the shared reader. An
/// error, and no shorter list, when it cannot read one input.
pub fn private_terms() -> Result<Vec<String>> {
    careerbrew_setup::redaction::terms_or_reason(&crate::root()?).map_err(Error::value)
}

/// `_clean(title, repos, terms, public_metrics)`.
pub fn clean(
    title: &str,
    repos: &BTreeSet<String>,
    terms: &[String],
    public_metrics: bool,
) -> Result<String> {
    let mut text = ticket().sub(title, "");
    let verb = prefix()
        .captures(&text)
        .and_then(|groups| groups[0].clone())
        .and_then(|head| {
            let head = py::lower(&head);
            VERBS.iter().find(|(k, _)| *k == head).map(|(_, v)| *v)
        })
        .unwrap_or("");
    text = prefix().sub(&text, "");
    let mut ordered = repos.iter().cloned().collect::<Vec<_>>();
    ordered.sort_by_key(|r| std::cmp::Reverse(py::len(r)));
    for repo in ordered {
        if py::len(&repo) >= 3 {
            let pattern = format!(r"(?:\b(?:the|a|an)\s+)?\b{}\b", py::escape(&repo));
            text = Re::new(&pattern, true).sub(&text, "an internal service");
        }
    }
    text =
        scrub::scrub_public(&Rules::python(), &text, terms, scrub::REPLACEMENT).map_err(privacy)?;
    if !public_metrics {
        text = no_numbers(&text);
    }
    text = py::strip_chars(&Re::new(r"\s+", false).sub(&text, " "), " .-:").to_owned();
    if text.is_empty() {
        return Ok(String::new());
    }
    let (first, rest) = text.split_once(' ').unwrap_or((&text, ""));
    let low = py::lower(first);
    if let Some((_, past)) = PAST.iter().find(|(k, _)| *k == low) {
        text = py::strip(&format!("{past} {rest}")).to_owned();
    } else if !verb.is_empty()
        && !low.ends_with("ed")
        && !PAST.iter().any(|(_, p)| py::lower(p) == low)
    {
        let mut chars = text.chars();
        let head = chars
            .next()
            .map(|c| py::lower(&c.to_string()))
            .unwrap_or_default();
        text = format!("{verb} {head}{}", chars.as_str());
    }
    let mut chars = text.chars();
    let head = chars
        .next()
        .map(|c| py::upper(&c.to_string()))
        .unwrap_or_default();
    Ok(format!("{head}{}.", chars.as_str()))
}

/// `_role(text, terms, public_metrics)`: scrubbed as public text, never put in past tense.
pub fn role(text: &str, terms: &[String], public_metrics: bool) -> Result<String> {
    let trimmed = py::strip(text);
    let mut clean = if trimmed.is_empty() {
        String::new()
    } else {
        scrub::scrub_public(&Rules::python(), trimmed, terms, scrub::REPLACEMENT)
            .map_err(privacy)?
    };
    if !clean.is_empty() && !public_metrics {
        clean = no_numbers(&clean);
    }
    Ok(py::strip_chars(&Re::new(r"\s+", false).sub(&clean, " "), " .-:").to_owned())
}

/// `_rank(item)`: (negated score, 0, at).
pub fn rank(item: &Value) -> (i64, i64, String) {
    let score = item
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|t| rank_of(&py_str(Some(t))))
        .max()
        .unwrap_or(0);
    let impact = crate::text_of(item.get("impact"));
    let title = crate::text_of(item.get("title"));
    let has_number = i64::from(number().search(&format!("{impact} {title}")));
    let impact_bonus = 3 * i64::from(truthy(item.get("impact")));
    (
        -(score + impact_bonus + 2 * has_number),
        0,
        crate::text_of(item.get("at")),
    )
}

pub struct Block {
    pub path: std::path::PathBuf,
    pub text: String,
    pub bullets: usize,
    pub public_metrics: bool,
    pub suspects: Vec<String>,
}

fn joined(intro: &str, picked: &[String]) -> String {
    let lines = picked.iter().map(|b| format!("• {b}")).collect::<Vec<_>>();
    format!("{intro}\n\n{}", lines.join("\n"))
}

/// The checked block before it is written: `build` up to its leak check.
pub struct Composed {
    pub text: String,
    pub bullets: usize,
    pub public_metrics: bool,
}

/// `build(role, max_bullets, since)` with the fallback intro (no model).
pub fn build(role: &str, max_bullets: usize, since: Option<&str>) -> Result<Block> {
    save(compose(role, max_bullets, since, &mut |intro| {
        Ok(intro.to_owned())
    })?)
}

/// `build` up to its leak check, writing nothing. `polish` is the model step:
/// it gets the intro and returns the text `models.complete` gives (the
/// intro itself when no model answers).
pub fn compose(
    role_text: &str,
    max_bullets: usize,
    since: Option<&str>,
    polish: &mut dyn FnMut(&str) -> Result<String>,
) -> Result<Composed> {
    compose_with_metrics(role_text, max_bullets, since, true, polish)
}

/// Compose a block with the caller's effective public metrics policy.
pub fn compose_with_metrics(
    role_text: &str,
    max_bullets: usize,
    since: Option<&str>,
    public_metrics: bool,
    polish: &mut dyn FnMut(&str) -> Result<String>,
) -> Result<Composed> {
    let terms = private_terms()?;
    let items = evidence::load()?
        .into_iter()
        .filter(|e| match since {
            Some(since) if !since.is_empty() => crate::text_of(e.get("at")).as_str() >= since,
            _ => true,
        })
        .collect::<Vec<_>>();
    let repos: BTreeSet<String> = items
        .iter()
        .filter(|e| truthy(e.get("repo")))
        .map(|e| {
            let repo = py_str(e.get("repo"));
            repo.rsplit('/').next().unwrap_or("").to_owned()
        })
        .collect();
    // `_ranked`: newest first on equal scores (both sorts are stable; `rank`
    // keeps its `(score, 0, at)` shape for the rust-18 oracle, so ties sort
    // on the score part only).
    let mut sorted = items.clone();
    sorted.sort_by_key(|a| std::cmp::Reverse(crate::text_of(a.get("at"))));
    sorted.sort_by_key(|item| {
        let (score, zero, _) = rank(item);
        (score, zero)
    });
    let mut picked: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    for it in &sorted {
        if matches!(
            it.get("kind").and_then(Value::as_str),
            Some("slack" | "zoom")
        ) {
            continue;
        }
        let mut base = crate::text_of(it.get("title"));
        if truthy(it.get("impact")) {
            base = format!("{base}: {}", py_str(it.get("impact")));
        }
        let line = clean(&base, &repos, &terms, public_metrics)?;
        let key = py::take(&py::lower(&line), 60);
        if py::len(&line) < 12 || seen.contains(&key) {
            continue;
        }
        let bare = prefix().sub(&ticket().sub(&base, ""), "");
        let said = if public_metrics {
            bare
        } else {
            no_numbers(&bare)
        };
        if (py::len(&line) as f64) < 0.5 * py::len(&said) as f64 {
            continue;
        }
        seen.insert(key);
        picked.push(line);
        if picked.len() >= max_bullets {
            break;
        }
    }
    let mut tags: Vec<String> = items
        .iter()
        .flat_map(|e| {
            e.get("tags")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .map(|t| py_str(Some(&t)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    tags.sort_by_key(|t| -rank_of(t));
    let focus = tags.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    let focus = if focus.is_empty() {
        "delivery".into()
    } else {
        focus
    };
    let lead = role(role_text, &terms, public_metrics)?;
    let focus_line = format!("Focused on {focus}.");
    let polished = polish(&focus_line)?;
    let cleaned = clean(&polished, &repos, &terms, public_metrics)?;
    let focus_line = if cleaned.is_empty() {
        if !public_metrics && no_numbers(&focus_line) != focus_line {
            return Err(Error::new(
                "PrivacyError",
                "LinkedIn block blocked: the focus line contains a number",
            ));
        }
        focus_line
    } else {
        cleaned
    };
    let intro = if lead.is_empty() {
        focus_line
    } else {
        format!("{lead}. {focus_line}")
    };
    let mut text = joined(&intro, &picked);
    while py::len(&text) > LIMIT && !picked.is_empty() {
        picked.pop();
        text = joined(&intro, &picked);
    }
    let mut leaks = canary::find_leaks(&text, &terms);
    if ticket().search(&text) {
        leaks.push("ticket-key".into());
    }
    for (src, icase) in &scrub::PUBLIC_PATTERNS[..4] {
        if Re::new(src, *icase).search(&text) {
            leaks.push(py::take(src, 12));
        }
    }
    if !leaks.is_empty() {
        return Err(Error::new(
            "PrivacyError",
            format!(
                "LinkedIn block blocked: {} item(s) would be published ({})",
                leaks.len(),
                leaks.join(", ")
            ),
        ));
    }
    Ok(Composed {
        text,
        bullets: picked.len(),
        public_metrics,
    })
}

/// The rest of `build`: writes `out/linkedin.md` and the metric row.
pub fn save(block: Composed) -> Result<Block> {
    let Composed {
        text,
        bullets,
        public_metrics,
    } = block;
    let out = crate::sub(&["out", "linkedin.md"])?;
    std::fs::write(&out, format!("{text}\n"))?;
    let at = when::iso_seconds(&crate::now()?.with_timezone(&chrono::Utc).fixed_offset());
    let row = careerbrew_setup::value::to_canon(
        &json!({"metric": "linkedin_bullets", "value": bullets, "at": at}),
    );
    crate::append_jsonl(&crate::sub(&["metrics.jsonl"])?, &[row])?;
    Ok(Block {
        path: out,
        suspects: allow::public_suspects(&text),
        bullets,
        public_metrics,
        text,
    })
}

/// `path()`.
pub fn path() -> Result<std::path::PathBuf> {
    crate::sub(&["out", "linkedin.md"])
}
