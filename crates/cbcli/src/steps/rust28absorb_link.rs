//! The ref reading of `work project absorb` for every kind (#452, rust-28n):
//! `research.detect` (links, files and `owner/repo` too), `research._tokens`,
//! `projects._source_ref` and `projects.no_reader`, over the printable ASCII
//! refs Python reads the same way.
//!
//! Absorb keeps its strict URL checks. Refresh and source selection also
//! read bracketed IPv6 literals and preserve the case of a zone after '%'.
use super::{channel_id, printable};
use std::path::PathBuf;

/// `projects.SIGN_IN_HOSTS`: links that open a sign-in page.
const SIGN_IN_HOSTS: [&str; 8] = [
    "docs.google.com",
    "drive.google.com",
    "outlook.office.com",
    "outlook.office365.com",
    "outlook.live.com",
    "sharepoint.com",
    "teams.microsoft.com",
    "slack.com",
];

/// The parts of `urlsplit` that `research` reads.
struct Split<'a> {
    scheme: String,
    netloc: &'a str,
    path: &'a str,
}

/// `urllib.parse.urlsplit(url)` for printable ASCII text with no leading
/// space; None for anything else and for brackets in the host part.
fn urlsplit(url: &str) -> Option<Split<'_>> {
    if url.chars().any(char::is_control) || url.starts_with(' ') {
        return None;
    }
    let parsed = split(url)?;
    (!parsed.netloc.contains('[')).then_some(parsed)
}

/// The split itself, on text `urlsplit` no longer changes.
fn split(url: &str) -> Option<Split<'_>> {
    let mut rest = url;
    let mut scheme = String::new();
    if let Some(at) = url.find(':') {
        let head = &url[..at];
        let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
        if at > 0 && head.as_bytes()[0].is_ascii_alphabetic() && head.chars().all(ok) {
            scheme = head.to_ascii_lowercase();
            rest = &url[at + 1..];
        }
    }
    let mut netloc = "";
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        netloc = &after[..end];
        rest = &after[end..];
        let info = netloc.rsplit('@').next()?;
        if netloc.contains(['[', ']']) && careerbrew_sources::http::policy_host(info) == info {
            return None;
        }
    }
    let rest = rest.split('#').next().unwrap_or("");
    let path = rest.split('?').next().unwrap_or("");
    Some(Split {
        scheme,
        netloc,
        path,
    })
}

/// `SplitResult.hostname`: Some(None) for no host; None for a `%` zone.
fn hostname(netloc: &str) -> Option<Option<String>> {
    let info = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let host = info.split_once(':').map_or(info, |(h, _)| h);
    if host.is_empty() {
        return Some(None);
    }
    if host.contains('%') {
        return None;
    }
    Some(Some(host.to_lowercase()))
}

/// The text `urlsplit` reads: no leading control or space, no tab or newline.
fn cleaned(url: &str) -> String {
    url.trim_start_matches(|c: char| c <= ' ')
        .replace(['\t', '\r', '\n'], "")
}

/// `_checknetloc`: false where NFKC adds a separator and Python raises.
fn netloc_ok(netloc: &str) -> bool {
    use unicode_normalization::UnicodeNormalization;
    let bare: String = netloc.chars().filter(|c| !"@:#?".contains(*c)).collect();
    let folded: String = bare.nfkc().collect();
    netloc.is_ascii() || bare == folded || !folded.contains(['/', '?', '#', '@', ':'])
}

/// `SplitResult.hostname` of any text: "" for no host. A `%` zone keeps its
/// case.
fn any_host(netloc: &str) -> String {
    let info = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let host = if info.starts_with('[') {
        careerbrew_sources::http::policy_host(info)
    } else {
        info.split_once(':').map_or(info, |(h, _)| h)
    };
    match host.split_once('%') {
        Some((head, zone)) => format!("{}%{zone}", head.to_lowercase()),
        None => host.to_lowercase(),
    }
}

/// `urlsplit(reference).hostname` of any link, "" for no host. None where
/// Python raises.
pub(in crate::steps) fn python_host(reference: &str) -> Option<String> {
    let url = cleaned(reference);
    let netloc = split(&url)?.netloc;
    netloc_ok(netloc).then(|| any_host(netloc))
}

/// `host` with each character but a lowercase ASCII letter, a digit, `.`,
/// `_` and `-` spelled as its number between `|` marks. Two texts stay equal,
/// or one stays the dot suffix of the other, as they were.
pub(in crate::steps) fn stand_in(host: &str) -> String {
    host.chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c) {
                c.to_string()
            } else {
                format!("|{:x}|", u32::from(c))
            }
        })
        .collect()
}

/// A short ASCII link the host checks read as they read `reference`: the
/// same scheme, and the host as [`stand_in`] spells it. A ref with no `://`
/// stays. None where Python raises.
pub(in crate::steps) fn checkable(reference: &str) -> Option<String> {
    if !reference.contains("://") {
        return Some(reference.to_owned());
    }
    let url = cleaned(reference);
    let u = split(&url)?;
    if !netloc_ok(u.netloc) {
        return None;
    }
    // Python makes the whole host small, a part after `%` too.
    let host = any_host(u.netloc).to_lowercase();
    // Reading recognizes loopback before it consults the allowed hosts.
    let host = if host == "::1" {
        "localhost".to_owned()
    } else {
        stand_in(&host)
    };
    let scheme = if u.scheme.is_empty() { "x" } else { &u.scheme };
    Some(format!("{scheme}://{host}/"))
}

/// Python's `\w`.
fn python_word(c: char) -> bool {
    c == '_' || (c.is_alphanumeric() && !unicode_normalization::char::is_combining_mark(c))
}

/// `projects._source_ref(kind, ref)` for text outside printable ASCII, or
/// with outer spaces, which `source_ref` does not judge. Answers as it does.
pub(in crate::steps) fn outside_ascii(kind: &str, reference: &str) -> Option<Result<String, ()>> {
    let space = |c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c);
    let r = reference.trim_matches(space);
    if kind == "chat" && channel_id(r) {
        return Some(Ok(r[1..].to_owned()));
    }
    if !r.contains("://") {
        // Only a file of a `doc` source is saved under another text.
        if kind == "doc" && !r.is_empty() && !r.starts_with('#') {
            let path = local_path(r)?;
            if path.is_file() {
                return Some(Ok(path.canonicalize().ok()?.to_str()?.to_owned()));
            }
        }
        return Some(Ok(r.to_owned()));
    }
    let url = cleaned(r);
    let u = split(&url)?;
    if !netloc_ok(u.netloc) {
        // `normalize_sources` keeps a link `urlsplit` cannot read.
        return Some(Ok(reference.to_owned()));
    }
    let browse = regex::Regex::new(r"/browse/([A-Z][A-Z0-9]+-\d+)").ok()?;
    let host = any_host(u.netloc);
    let github = host == "github.com" || host.starts_with("github.");
    let p = parts(u.path);
    let item = github
        && p.len() >= 4
        && matches!(p[2], "pull" | "issues")
        && !p[3].is_empty()
        && p[3].chars().all(char::is_numeric);
    let (found, saved) = if u.path.starts_with("/pages/") {
        ("url", r.to_owned())
    } else if let Some(key) = browse.captures(u.path) {
        ("tracker", key[1].to_owned())
    } else if item {
        let mut short = format!("//{}/{}", u.netloc, p[..4].join("/"));
        if !u.scheme.is_empty() {
            short = format!("{}:{short}", u.scheme);
        }
        ("url", short)
    } else if github && p.len() >= 2 {
        ("repo", format!("{}/{}", p[0], p[1]))
    } else if let Some(id) = (host == "docs.google.com")
        .then(|| after_marker(u.path, "/d/", |c| python_word(c) || c == '-'))
        .flatten()
    {
        ("doc", id)
    } else if let Some(id) = host
        .ends_with("slack.com")
        .then(|| after_marker(u.path, "/archives/", python_word))
        .flatten()
    {
        ("chat", id)
    } else {
        ("url", r.to_owned())
    };
    Some(if found == kind {
        Ok(saved)
    } else if kind != "url" {
        Err(())
    } else {
        Ok(r.to_owned())
    })
}

/// `[p for p in path.split("/") if p]`.
fn parts(path: &str) -> Vec<&str> {
    path.split('/').filter(|p| !p.is_empty()).collect()
}

/// `research.github_item(ref)`: the owner/repo/item path of a GitHub PR or
/// issue link, Some(None) for any other link.
pub(in crate::steps) fn github_item(reference: &str) -> Option<Option<Vec<String>>> {
    let u = split(reference)?;
    // A host with a `%xx` code is read too: `urllib` decodes it to send.
    let host = any_host(u.netloc);
    let p = parts(u.path);
    let github = host == "github.com" || host.starts_with("github.");
    let item = github
        && !u.path.starts_with("/pages/")
        && p.len() >= 4
        && matches!(p[2], "pull" | "issues")
        && !p[3].is_empty()
        && p[3].bytes().all(|b| b.is_ascii_digit());
    Some(item.then(|| p[..4].iter().map(|s| (*s).to_owned()).collect()))
}

/// `re.search(marker + "(<run>)", path)`: the first run after any
/// `marker` (a run of at least one char `take` keeps).
fn after_marker(path: &str, marker: &str, take: impl Fn(char) -> bool) -> Option<String> {
    for (at, _) in path.char_indices() {
        let Some(rest) = path[at..].strip_prefix(marker) else {
            continue;
        };
        let run: String = rest.chars().take_while(|c| take(*c)).collect();
        if !run.is_empty() {
            return Some(run);
        }
    }
    None
}

/// `re.search(r"/browse/([A-Z][A-Z0-9]+-\d+)", path)`.
fn browse_key(path: &str) -> Option<String> {
    for (at, _) in path.char_indices() {
        let Some(rest) = path[at..].strip_prefix("/browse/") else {
            continue;
        };
        let b = rest.as_bytes();
        if !b.first().is_some_and(u8::is_ascii_uppercase) {
            continue;
        }
        let key = 1 + b[1..]
            .iter()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            .count();
        if key < 2 || b.get(key) != Some(&b'-') {
            continue;
        }
        let digits = b[key + 1..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if digits == 0 {
            continue;
        }
        return Some(rest[..key + 1 + digits].to_owned());
    }
    None
}

/// The `"://" in r` branch of `research.detect`.
fn detect_link(r: &str) -> Option<(&'static str, String)> {
    let u = urlsplit(r)?;
    if u.path.starts_with("/pages/") {
        return Some(("url", r.to_owned()));
    }
    if let Some(key) = browse_key(u.path) {
        return Some(("tracker", key));
    }
    let host = hostname(u.netloc)?.unwrap_or_default();
    if host == "github.com" || host.starts_with("github.") {
        let p = parts(u.path);
        if let Some(item) = github_item(r)? {
            // `u._replace(path=..., query="", fragment="").geturl()`; a
            // GitHub host means a non-empty netloc.
            let mut url = format!("//{}/{}", u.netloc, item.join("/"));
            if !u.scheme.is_empty() {
                url = format!("{}:{url}", u.scheme);
            }
            return Some(("url", url));
        }
        if p.len() >= 2 {
            return Some(("repo", format!("{}/{}", p[0], p[1])));
        }
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if host == "docs.google.com" {
        if let Some(id) = after_marker(u.path, "/d/", |c| word(c) || c == '-') {
            return Some(("doc", id));
        }
    }
    if host.ends_with("slack.com") {
        if let Some(id) = after_marker(u.path, "/archives/", word) {
            return Some(("chat", id));
        }
    }
    Some(("url", r.to_owned()))
}

/// `Path(r).expanduser()` as a path to stat, when `pathlib` and the OS
/// read it the same way.
fn local_path(r: &str) -> Option<PathBuf> {
    if r.ends_with('/') || r.ends_with("/.") {
        return None;
    }
    if r == "~" || r.starts_with("~/") {
        let home = std::env::var("HOME").ok().filter(|h| !h.is_empty())?;
        return Some(PathBuf::from(home).join(r.trim_start_matches('~').trim_start_matches('/')));
    }
    if r.starts_with('~') {
        return None;
    }
    Some(PathBuf::from(r))
}

/// `research.detect(r)` for a stripped ref: Some(Ok((kind, normalized))),
/// Some(Err(())) where Python raises `ReadError` ("cannot tell what ..."),
/// None for a ref this port cannot judge.
pub(super) fn detect(r: &str) -> Option<Result<(&'static str, String), ()>> {
    if r.chars().any(char::is_control) || r.trim() != r {
        return None;
    }
    // Outside ASCII, a link or a file is judged; Python's `\w` reads more
    // letters than the other forms here.
    if !printable(r) && !r.contains("://") && !local_path(r).is_some_and(|path| path.is_file()) {
        return None;
    }
    if let Some(rest) = r.strip_prefix('t') {
        if rest.len() >= 3 && rest.bytes().all(|b| b.is_ascii_digit()) {
            return Some(Ok(("task", r.to_owned())));
        }
    }
    if let Some(rest) = r.strip_prefix('#') {
        let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
        if !rest.is_empty() && rest.chars().all(word) {
            let norm = if channel_id(r) { rest } else { r };
            return Some(Ok(("chat", norm.to_owned())));
        }
    }
    if let Some((key, number)) = r.split_once('-') {
        let upper_digits = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        };
        if key.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
            && upper_digits(&key[1..])
            && !number.is_empty()
            && number.bytes().all(|c| c.is_ascii_digit())
        {
            return Some(Ok(("tracker", r.to_owned())));
        }
    }
    if r.contains("://") {
        return detect_link(r).map(Ok);
    }
    if !r.is_empty() {
        let path = local_path(r)?;
        if path.is_file() {
            let real = path.canonicalize().ok()?;
            let text = real.to_str()?;
            if text.chars().any(char::is_control) {
                return None;
            }
            return Some(Ok(("doc", text.to_owned())));
        }
    }
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if let Some((owner, repo)) = r.split_once('/') {
        if !owner.is_empty()
            && !repo.is_empty()
            && owner.chars().all(word)
            && repo.chars().all(word)
        {
            return Some(Ok(("repo", r.to_owned())));
        }
    }
    Some(Err(()))
}

/// `research._tokens(kind, ref)`, without repeats; None where Python's
/// `lower()` or `urlsplit` may read the ref another way.
pub(super) fn tokens(kind: &str, reference: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = match kind {
        "tracker" => vec![format!(
            "tracker:{}",
            reference.split('-').next().unwrap_or("")
        )],
        "repo" if printable(reference) => {
            let owner = reference.split('/').next().unwrap_or("");
            vec![
                format!("repo:{}", owner.to_ascii_lowercase()),
                format!("repo:{}", reference.to_ascii_lowercase()),
            ]
        }
        "url" => {
            let u = urlsplit(reference)?;
            let host = hostname(u.netloc)?.unwrap_or_default();
            let mut found = vec![format!("host:{host}")];
            if let Some(item) = github_item(reference)? {
                found.extend(tokens("repo", &format!("{}/{}", item[0], item[1]))?);
            }
            found
        }
        "chat" if printable(reference) => vec![format!("chat:{}", reference.to_ascii_lowercase())],
        "repo" | "chat" => return None,
        _ => vec![format!("{kind}:{reference}")],
    };
    let mut seen: Vec<String> = Vec::new();
    out.retain(|t| {
        let fresh = !seen.contains(t);
        seen.push(t.clone());
        fresh
    });
    Some(out)
}

/// `projects._source_ref(kind, ref)`: Some(Ok(ref to save)), Some(Err(()))
/// where it raises `ProjectError` (a link saved under another kind), None
/// where this port cannot judge.
pub(in crate::steps) fn source_ref(kind: &str, reference: &str) -> Option<Result<String, ()>> {
    // `ref.strip()` comes first.
    let reference = careerbrew_policy::text::strip(reference);
    if kind == "memory" {
        return Some(Ok(reference.to_owned()));
    }
    if reference.chars().any(char::is_control) {
        return None;
    }
    if kind == "chat" && channel_id(reference) {
        return Some(Ok(reference[1..].to_owned()));
    }
    Some(match detect(reference)? {
        Err(()) => Ok(reference.to_owned()),
        Ok((found, normalized)) if found == kind => Ok(normalized),
        Ok(_) if reference.contains("://") && kind != "url" => Err(()),
        Ok(_) => Ok(reference.to_owned()),
    })
}

/// `urlsplit(ref).path.startswith("/pages/")`: `add_source` saves such a
/// `repo` link as a `url`. None where this port cannot judge.
pub(super) fn pages_link(reference: &str) -> Option<bool> {
    Some(urlsplit(reference)?.path.starts_with("/pages/"))
}

/// `projects.no_reader(ref, kind)` with no plugin installed (every host is
/// allowed and no plugin reads for the agent): the sign-in host reason, or
/// "" when careerbrew can try.
pub(in crate::steps) fn no_reader(reference: &str) -> Option<String> {
    if !reference.contains("://") {
        return Some(String::new());
    }
    let u = urlsplit(reference)?;
    let host = hostname(u.netloc)?.unwrap_or_default();
    for h in SIGN_IN_HOSTS {
        if host == h || host.ends_with(&format!(".{h}")) {
            return Some(format!(
                "careerbrew has no reader for {host} links (they open a sign-in page)"
            ));
        }
    }
    Some(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_paths_stay_urls_even_when_they_look_like_issues() {
        for url in [
            "https://github.example.com/pages/sample/site/index.html?view=full#top",
            "https://github.example.com/pages/demo/issues/42/report.html?q=1#section",
        ] {
            assert_eq!(github_item(url), Some(None));
            assert_eq!(detect(url), Some(Ok(("url", url.to_owned()))));
        }
    }
}
