//! Canary outputs (rust-04e): `privacy.assert_clean`, `privacy.redact` and
//! `privacy._names_private_path` over supplied text and terms.
//!
//! `assert_clean` refuses with term ids only, never term text. `redact`
//! returns the text unchanged when no term matches, else the normalized
//! text with the matches of all terms hidden at once (Python replaced one
//! term after the other).

use crate::allow::PyError;
use crate::canary::Rules;
use crate::text;

/// The `privacy.PrivacyError` of `assert_clean`: a count, the place and ids.
pub fn assert_clean(
    rules: &Rules,
    text_in: &str,
    place: &str,
    terms: &[String],
) -> Result<(), PyError> {
    let leaks = rules.find_leaks(text_in, terms);
    if leaks.is_empty() {
        return Ok(());
    }
    Err(PyError::new(
        "PrivacyError",
        format!(
            "blocked: {} sensitive term(s) would leave the data root via {}: {}",
            leaks.len(),
            place,
            leaks.join(", ")
        ),
    ))
}

/// The replacement `privacy.redact` writes for each match.
pub const REDACTED: &str = "[REDACTED]";

impl Rules {
    /// `privacy.redact` over supplied terms. All terms match the unchanged
    /// text and are hidden at once, so no term order leaves a part of one.
    /// Matches that overlap get one mark, matches that only touch get one
    /// each. A third match that spans the border joins them, as in two copies
    /// of `holtholt` with a space. A text without a match returns as it is,
    /// else normalized.
    pub fn redact(&self, text_in: &str, terms: &[String]) -> String {
        let chars: Vec<char> = text::normalize(text_in).chars().collect();
        let spans = self.spans(terms, &chars);
        if spans.is_empty() {
            return text_in.to_owned();
        }
        hide(&chars, spans, REDACTED)
    }

    /// The spans `redact` hides, as char (start, end) of the normalized text.
    fn spans(&self, terms: &[String], chars: &[char]) -> Vec<(usize, usize)> {
        let mut spans: Vec<(usize, usize)> = terms
            .iter()
            .flat_map(|t| self.match_spans(t, chars))
            .collect();
        if !spans.is_empty() {
            self.add_freed_pairs(terms, chars, &mut spans);
        }
        spans
    }

    /// A two-char term must stand alone. Add those that do so only once a
    /// match beside them is hidden, so the shown text holds none. The term is
    /// matched on the unchanged chars; only its borders count hidden chars.
    fn add_freed_pairs(&self, terms: &[String], chars: &[char], spans: &mut Vec<(usize, usize)>) {
        let len = chars.len();
        let mut spelled = vec![false; len];
        for t in terms {
            if text::len(&text::normalize(t)) == 2 {
                for start in self.pair_starts(t, chars) {
                    spelled[start] = true;
                }
            }
        }
        let mut hidden = vec![false; len];
        for &(start, end) in spans.iter() {
            hidden[start..end].fill(true);
        }
        let mut todo: Vec<usize> = (0..len).filter(|&s| spelled[s]).collect();
        while let Some(s) = todo.pop() {
            let open = |i: usize| hidden[i] || !is_word(chars[i]);
            if !spelled[s] || !((s == 0 || open(s - 1)) && (s + 2 == len || open(s + 2))) {
                continue;
            }
            spelled[s] = false;
            spans.push((s, s + 2));
            hidden[s..s + 2].fill(true);
            // Only a pair that borders these two chars can change.
            let near = s.saturating_sub(2)..len.min(s + 3);
            todo.extend(near.filter(|&n| spelled[n]));
        }
    }
}

/// `chars` with `mark` over the spans: one mark for spans that overlap.
pub(crate) fn hide(chars: &[char], mut spans: Vec<(usize, usize)>, mark: &str) -> String {
    spans.sort_unstable();
    let mut out = String::new();
    let mut at = 0;
    for (start, end) in spans {
        if start >= at {
            out.extend(&chars[at..start]);
            out.push_str(mark);
        }
        at = at.max(end);
    }
    out.extend(&chars[at..]);
    out
}

/// `privacy.redact` with CPython's rules.
pub fn redact(text_in: &str, terms: &[String]) -> String {
    Rules::python().redact(text_in, terms)
}

/// For each char of the normalized `text_in` that is not a line break:
/// whether `redact` hides it.
pub fn hidden(text_in: &str, terms: &[String]) -> Vec<bool> {
    let chars: Vec<char> = text::normalize(text_in).chars().collect();
    let mut mask = vec![false; chars.len()];
    for (start, end) in Rules::python().spans(terms, &chars) {
        mask[start..end].fill(true);
    }
    chars
        .iter()
        .zip(mask)
        .filter_map(|(&c, hidden)| (c != '\n').then_some(hidden))
        .collect()
}

/// `redact` under its old second name. Remove after #2873.
pub fn redact_union(text_in: &str, terms: &[String]) -> String {
    redact(text_in, terms)
}

/// Whether a cut after `at` chars of `text_in` leaves part of a term behind:
/// the kept part, hidden alone, is not where the hidden whole text starts.
pub fn splits_term(text_in: &str, at: usize, terms: &[String]) -> bool {
    let kept: String = text_in.chars().take(at).collect();
    if kept.len() == text_in.len() {
        return false;
    }
    let whole = redact(text_in, terms);
    whole != text_in
        && !text::normalize(&whole).starts_with(&text::normalize(&redact(&kept, terms)))
}

/// The first `limit` chars of `text_in`. A term that lies on the cut is hidden
/// in the whole text first, so no part of it stays. Python cuts first, so the
/// two differ only then.
pub fn cut(text_in: &str, limit: usize, terms: &[String]) -> String {
    if splits_term(text_in, limit, terms) {
        redact(text_in, terms).chars().take(limit).collect()
    } else {
        text_in.chars().take(limit).collect()
    }
}

/// All of `text_in`, for a store that once cut it at `old_limit`. Its terms are
/// hidden as before: when that cut would split one.
pub fn uncut(text_in: &str, old_limit: usize, terms: &[String]) -> String {
    if splits_term(text_in, old_limit, terms) {
        redact(text_in, terms)
    } else {
        text_in.to_owned()
    }
}

/// `text_in`, longer than `limit`, cut at its last space within the limit, with
/// `edge` marks trimmed and "…" added. Hides first, as `cut` does.
pub fn cut_at_word(text_in: &str, limit: usize, edge: &str, terms: &[String]) -> String {
    let short = |t: &str| {
        let head: String = t.chars().take(limit).collect();
        let kept = head.rsplit_once(' ').map_or(head.as_str(), |(a, _)| a);
        kept.trim_end_matches(|c| edge.contains(c)).to_owned()
    };
    let kept = short(text_in);
    if splits_term(text_in, limit, terms) || splits_term(text_in, kept.chars().count(), terms) {
        format!("{}…", short(&redact(text_in, terms)))
    } else {
        format!("{kept}…")
    }
}

/// `re` `\w` in a str pattern: `isalnum` or `_`.
fn is_word(c: char) -> bool {
    c == '_' || text::is_alnum(c)
}

/// `[\w.-]`, a char of a path name after `private/`.
fn is_name(c: char) -> bool {
    is_word(c) || c == '.' || c == '-'
}

/// `privacy._PATH_START`: a char that can open a path.
fn opens_path(c: char) -> bool {
    text::is_space(c) || "([{<\"'`=:,".contains(c)
}

/// `privacy._SYSTEM_DIRS`: the macOS system roots under `/private`.
const SYSTEM_DIRS: &[&str] = &["tmp", "var", "etc"];

/// `privacy._names_private_path`: a path through a `private/` folder. The
/// bare word `private/` and macOS system paths (`/private/tmp`) do not count.
pub fn names_private_path(text_in: &str) -> bool {
    let t: Vec<char> = text_in.chars().collect();
    let head: Vec<char> = "private/".chars().collect();
    let mut i = 0;
    while i + head.len() <= t.len() {
        let starts = t[i..].starts_with(&head) && (i == 0 || !is_name(t[i - 1]));
        let name_end = if starts {
            let from = i + head.len();
            from + t[from..].iter().take_while(|&&c| is_name(c)).count()
        } else {
            0
        };
        if !starts || name_end == i + head.len() {
            i += 1;
            continue;
        }
        let name: String = t[i + head.len()..name_end].iter().collect();
        let path_start = i == 1 || (i >= 2 && opens_path(t[i - 2]));
        let system_root =
            i >= 1 && t[i - 1] == '/' && path_start && SYSTEM_DIRS.contains(&name.as_str());
        if !system_root {
            return true;
        }
        i = name_end;
    }
    false
}
