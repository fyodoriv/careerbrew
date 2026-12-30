//! Bounded recorded HTTP transport and host/redirect authorization.

use crate::{Result, SourceError};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Remove hidden content before counting or saving readable page text.
pub fn without_scripts_and_styles(html: &str) -> std::borrow::Cow<'_, str> {
    use regex::Regex;
    use std::sync::LazyLock;
    static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<script\b[^>]*>.*?</script\s*>|<style\b[^>]*>.*?</style\s*>").unwrap()
    });
    HIDDEN.replace_all(html, "\n")
}

/// Reject short password prompts before either reader treats them as content.
pub fn page_text(html: &str) -> std::result::Result<std::borrow::Cow<'_, str>, &'static str> {
    use regex::Regex;
    use std::sync::LazyLock;
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]+>").unwrap());
    static PASSWORD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)<input\s[^>]*?\btype\s*=\s*["']?password(?:["'\s/>])"#).unwrap()
    });
    if PASSWORD.is_match(html) {
        let visible = without_scripts_and_styles(html);
        if PASSWORD.is_match(&visible)
            && TAG
                .replace_all(&visible, "\n")
                .split_whitespace()
                .nth(20)
                .is_none()
        {
            return Err("page requires sign-in");
        }
    }
    Ok(TAG.replace_all(html, "\n"))
}

pub const TIMEOUT_SECONDS: u64 = 30;
pub const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_REDIRECTS: usize = 10;
const PLAIN_HEADERS: &[&str] = &[
    "user-agent",
    "accept",
    "accept-language",
    "content-type",
    "content-length",
    "host",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn parse_url(url: &str) -> Result<Url> {
    // Another reader of the same text may see another host in these.
    if url
        .chars()
        .any(|c| c == '\\' || c.is_whitespace() || c.is_control())
    {
        return Err(SourceError::value("invalid URL character"));
    }
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| SourceError::value("invalid URL"))?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(SourceError::value("unsupported URL scheme"));
    }
    // `urllib` never sends the part after `#`.
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    // A query can follow the host with no slash, and `urllib` then asks `/?…`.
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(split);
    let path = match tail.starts_with('/') {
        true => tail.to_owned(),
        false => format!("/{tail}"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !host.contains(']') && port.chars().all(|c| c.is_ascii_digit()) => (
            host,
            port.parse::<u16>()
                .map_err(|_| SourceError::value("invalid URL port"))?,
        ),
        // Python reads the text after a `:` as a port and fails on it, so it
        // is never part of the host that the policy checks.
        _ if authority.contains(':') && !authority.contains(']') => {
            return Err(SourceError::value("invalid URL port"))
        }
        _ => (authority, if scheme == "https" { 443 } else { 80 }),
    };
    if host.is_empty() || authority.contains('@') {
        return Err(SourceError::value("invalid URL authority"));
    }
    Ok(Url {
        scheme,
        host: host.to_lowercase(),
        port,
        path,
    })
}

/// True when `ureq` would send another path or query than `urllib`, which
/// sends the text as it is: a `.` or `..` segment of the path (also written
/// `%2e`), a backslash, or a character that `ureq` percent-encodes. A name
/// that starts with a dot, such as `.github`, goes out unchanged.
pub fn rewritten(url: &str) -> bool {
    let path = url.split_once('?').map_or(url, |(path, _)| path);
    path.split('/').any(|segment| {
        let segment = segment.to_ascii_lowercase().replace("%2e", ".");
        segment == "." || segment == ".."
    }) || url.contains(['\\', '"', '<', '>', '^', '{', '}', '`'])
        || url
            .split_once('?')
            .is_some_and(|(_, query)| query.contains('\''))
}

/// The host a policy checks. `parse_url` keeps the brackets and the port of an
/// IPv6 literal; Python's `hostname` has neither.
pub fn policy_host(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .filter(|(literal, port)| {
            // Python refuses brackets around anything but an IPv6 address.
            let address = literal
                .split_once('%')
                .map_or(*literal, |(address, _)| address);
            address.parse::<std::net::Ipv6Addr>().is_ok()
                && (port.is_empty()
                    || port
                        .strip_prefix(':')
                        .is_some_and(|digits| digits.bytes().all(|b| b.is_ascii_digit())))
        })
        .map_or(host, |(literal, _)| literal)
}

pub fn host_allowed(host: &str, allowed: Option<&[String]>) -> bool {
    let host = policy_host(host);
    if matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return true;
    }
    allowed.is_none_or(|hosts| {
        hosts
            .iter()
            .any(|allowed| host == allowed || host.ends_with(&format!(".{allowed}")))
    })
}

pub fn check_host(url_or_host: &str, allowed: Option<&[String]>) -> Result<()> {
    let host = if url_or_host.contains("://") {
        parse_url(url_or_host)?.host
    } else {
        url_or_host.to_lowercase()
    };
    if host_allowed(&host, allowed) {
        Ok(())
    } else {
        Err(SourceError::connector(format!(
            "host {} is not in the plugin policy allowed_hosts",
            policy_host(&host)
        )))
    }
}

/// Whether both addresses have one scheme, host and port. An address this
/// parser refuses has no origin.
pub fn same_origin(a: &str, b: &str) -> bool {
    matches!(
        (parse_url(a), parse_url(b)),
        (Ok(a), Ok(b)) if (&a.scheme, &a.host, a.port) == (&b.scheme, &b.host, b.port)
    )
}

/// Authorize one redirect before any credential can move. The caller owns the
/// request scope; this pure decision reads no network or process state.
pub fn redirect(
    source: &str,
    target: &str,
    headers: &[String],
    allowed: Option<&[String]>,
) -> Result<String> {
    check_host(target, allowed)?;
    let old = parse_url(source)?;
    let new = parse_url(target)?;
    if old.scheme == "https" && new.scheme != "https" {
        return Err(SourceError::connector(format!(
            "redirect from HTTPS to plain HTTP refused ({})",
            policy_host(&new.host)
        )));
    }
    let another_origin = (&old.scheme, &old.host, old.port) != (&new.scheme, &new.host, new.port);
    if another_origin
        && headers
            .iter()
            .any(|name| !PLAIN_HEADERS.contains(&name.to_ascii_lowercase().as_str()))
    {
        return Err(SourceError::connector(format!(
            "redirect to another address refused for a request that carries a token ({})",
            policy_host(&new.host)
        )));
    }
    Ok(target.to_owned())
}

pub fn fixture_path(root: &Path, url: &str, extension: &str) -> Result<PathBuf> {
    let parsed = parse_url(url)?;
    let raw = parsed
        .path
        .split(['?', '#'])
        .next()
        .unwrap_or("/")
        .trim_matches('/');
    // Like `connectors._fixture_path`: a run of other characters is one `_`.
    let mut key = String::new();
    let mut in_run = false;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            key.push(c);
            in_run = false;
        } else if !in_run {
            key.push('_');
            in_run = true;
        }
    }
    if key.is_empty() {
        key.push_str("root");
    }
    Ok(root.join(parsed.host).join(format!("{key}{extension}")))
}

/// `<key>@<part of the query>.json` beside `<key>.json`: a recorded answer for
/// the requests whose query holds that part. The longest part wins.
pub fn narrowed(path: &Path, url: &str) -> Option<PathBuf> {
    let query = url.split_once('?')?.1;
    let start = format!("{}@", path.file_stem()?.to_str()?);
    std::fs::read_dir(path.parent()?)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let part = name.strip_prefix(&start)?.strip_suffix(".json")?;
            query.contains(part).then(|| (part.len(), entry.path()))
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, found)| found)
}

fn bounded_read(path: &Path) -> Result<Vec<u8>> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() > MAX_RESPONSE_BYTES {
        return Err(SourceError::new(
            "OSError",
            "recorded response exceeds its bound",
        ));
    }
    Ok(std::fs::read(path)?)
}

pub fn get_bytes(root: &Path, url: &str, allowed: Option<&[String]>) -> Result<Vec<u8>> {
    check_host(url, allowed)?;
    for extension in [".json", ".xml", ".html", ".csv"] {
        let path = fixture_path(root, url, extension)?;
        // A `.json` answer can be narrowed by the query, as in `get_json`.
        let path = match extension {
            ".json" => narrowed(&path, url).unwrap_or(path),
            _ => path,
        };
        if path.exists() {
            return bounded_read(&path);
        }
    }
    Err(SourceError::missing())
}

pub fn get_json(root: &Path, url: &str, allowed: Option<&[String]>) -> Result<Value> {
    check_host(url, allowed)?;
    let path = fixture_path(root, url, ".json")?;
    let bytes = bounded_read(&narrowed(&path, url).unwrap_or(path))?;
    let value: Value = serde_json::from_slice(&bytes)?;
    if let Some(status) = value.get("__status").and_then(Value::as_u64) {
        let mut error = SourceError::http(status.clamp(100, 599) as u16);
        if let Some(reason) = value.get("__reason").and_then(Value::as_str) {
            error.message = reason.to_owned();
        }
        return Err(error);
    }
    Ok(value)
}

/// The recorded answer to a POST as bytes, with `__status` as an HTTP error.
pub fn posted(root: &Path, url: &str, allowed: Option<&[String]>) -> Result<Vec<u8>> {
    check_host(url, allowed)?;
    let bytes = bounded_read(&fixture_path(root, url, ".json")?)?;
    let status = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|value| value.get("__status").and_then(Value::as_u64));
    match status {
        Some(status) => Err(SourceError::http(status.clamp(100, 599) as u16)),
        None => Ok(bytes),
    }
}

/// A request's allowed header names, used by synthetic credential controls.
pub fn secret_header_names(headers: &[String]) -> BTreeSet<String> {
    headers
        .iter()
        .filter(|name| !PLAIN_HEADERS.contains(&name.to_ascii_lowercase().as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_words_do_not_turn_a_sign_in_prompt_into_content() {
        for tag in ["script", "style"] {
            let words = "word ".repeat(30);
            let html = format!("<{tag}>\n{words}</{tag}>Sign in<input type='password'>");
            assert_eq!(page_text(&html).unwrap_err(), "page requires sign-in");
        }
    }

    #[test]
    fn a_password_field_alone_does_not_reject_a_long_page() {
        let field = "<input TYPE = 'password'>";
        assert!(page_text(&format!("{field}{}", "word ".repeat(20))).is_err());
        assert!(page_text(&format!("{field}{}", "word ".repeat(21))).is_ok());
    }

    #[test]
    fn a_redirect_from_https_to_plain_http_is_refused() {
        let error = super::redirect(
            "https://api.example.com/a",
            "http://api.example.com/a",
            &[],
            None,
        )
        .unwrap_err();
        assert!(
            error.message.contains("HTTPS to plain HTTP"),
            "{}",
            error.message
        );
    }

    #[test]
    fn wrong_suffix_and_cross_origin_credentials_fail() {
        let allowed = Some(vec!["example.com".to_owned()]);
        assert!(!host_allowed("badexample.com", allowed.as_deref()));
        assert!(redirect(
            "https://api.example.com/a",
            "https://api.example.org/b",
            &["authorization".into()],
            None
        )
        .is_err());
    }

    #[test]
    fn a_url_with_a_backslash_space_or_control_character_is_refused() {
        for url in [
            "https://example.org\\@api.example.com/",
            "https://api.example.com/a b",
            "https://api.example.com/\n",
            "https://api.example.com\t/",
            "https://api.example.com/\u{7}",
        ] {
            assert!(parse_url(url).is_err(), "{url:?}");
        }
    }

    #[test]
    fn a_query_right_after_the_host_asks_the_root_path() {
        let url = parse_url("https://calendar.example.com?feed=work").unwrap();
        assert_eq!(url.host, "calendar.example.com");
        assert_eq!(url.path, "/?feed=work");
    }

    #[test]
    fn the_part_after_a_hash_is_not_part_of_the_address() {
        for (url, path) in [
            ("https://calendar.example.com#part", "/"),
            ("https://calendar.example.com/a?x=1#part", "/a?x=1"),
            ("https://calendar.example.com#@other.example.com", "/"),
        ] {
            let url = parse_url(url).unwrap();
            assert_eq!(url.host, "calendar.example.com");
            assert_eq!(url.path, path);
        }
    }

    #[test]
    fn fixture_identity_ignores_query_and_bounds_pages() {
        let path = fixture_path(
            Path::new("/synthetic"),
            "https://api.example.com/a/b?x=1",
            ".json",
        )
        .unwrap();
        assert_eq!(path, Path::new("/synthetic/api.example.com/a_b.json"));
        let runs = fixture_path(
            Path::new("/synthetic"),
            "https://api.example.com/p/@current/query/",
            ".json",
        )
        .unwrap();
        assert_eq!(
            runs,
            Path::new("/synthetic/api.example.com/p_current_query.json")
        );
        assert_eq!(MAX_REDIRECTS, 10);
    }
}
