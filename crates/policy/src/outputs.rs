//! Canary outputs (rust-04e): `privacy.assert_clean`, `privacy.redact` and
//! `privacy._names_private_path` over supplied text and terms.
//!
//! `assert_clean` refuses with term ids only, never term text. `redact`
//! returns the text unchanged when no term matches, else the normalized
//! text with each term's matches replaced in term order, like `re.sub`.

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
    /// `privacy.redact` over supplied terms.
    pub fn redact(&self, text_in: &str, terms: &[String]) -> String {
        if self.find_leaks(text_in, terms).is_empty() {
            return text_in.to_owned();
        }
        let mut chars: Vec<char> = text::normalize(text_in).chars().collect();
        for t in terms {
            let spans = self.match_spans(t, &chars);
            if spans.is_empty() {
                continue;
            }
            let mut out = Vec::with_capacity(chars.len());
            let mut at = 0;
            for (s, e) in spans {
                out.extend_from_slice(&chars[at..s]);
                out.extend(REDACTED.chars());
                at = e;
            }
            out.extend_from_slice(&chars[at..]);
            chars = out;
        }
        chars.into_iter().collect()
    }

    /// `redact` when no term order is safe: the matches of all terms on the
    /// unchanged text, with overlapping ones merged, so no part of one stays.
    pub fn redact_union(&self, text_in: &str, terms: &[String]) -> String {
        if self.find_leaks(text_in, terms).is_empty() {
            return text_in.to_owned();
        }
        let chars: Vec<char> = text::normalize(text_in).chars().collect();
        let mut spans: Vec<(usize, usize)> = terms
            .iter()
            .flat_map(|t| self.match_spans(t, &chars))
            .collect();
        spans.sort_unstable();
        let mut out = String::new();
        let mut at = 0;
        for (start, end) in spans {
            if start >= at {
                out.extend(&chars[at..start]);
                out.push_str(REDACTED);
            }
            at = at.max(end);
        }
        out.extend(&chars[at..]);
        out
    }
}

/// `privacy.redact` with CPython's rules.
pub fn redact(text_in: &str, terms: &[String]) -> String {
    Rules::python().redact(text_in, terms)
}

/// `Rules::redact_union` with CPython's rules.
pub fn redact_union(text_in: &str, terms: &[String]) -> String {
    Rules::python().redact_union(text_in, terms)
}

/// Whether a cut after `at` chars of `text_in` leaves part of a term behind:
/// the kept part, hidden alone, is not where the hidden whole text starts.
pub fn splits_term(text_in: &str, at: usize, terms: &[String]) -> bool {
    let kept: String = text_in.chars().take(at).collect();
    if kept.len() == text_in.len() {
        return false;
    }
    let whole = redact_union(text_in, terms);
    whole != text_in
        && !text::normalize(&whole).starts_with(&text::normalize(&redact_union(&kept, terms)))
}

/// The first `limit` chars of `text_in`. A term that lies on the cut is hidden
/// in the whole text first, so no part of it stays. Python cuts first, so the
/// two differ only then.
pub fn cut(text_in: &str, limit: usize, terms: &[String]) -> String {
    if splits_term(text_in, limit, terms) {
        redact_union(text_in, terms).chars().take(limit).collect()
    } else {
        text_in.chars().take(limit).collect()
    }
}

/// All of `text_in`, for a store that once cut it at `old_limit`. Its terms are
/// hidden as before: when that cut would split one.
pub fn uncut(text_in: &str, old_limit: usize, terms: &[String]) -> String {
    if splits_term(text_in, old_limit, terms) {
        redact_union(text_in, terms)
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
        format!("{}…", short(&redact_union(text_in, terms)))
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
