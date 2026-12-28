//! The rest of the plain `day start` (rust-29h): the sign-in probe
//! (`gate.run_verify`), the handoff rechecks it runs, the checkout labels
//! (`start.labels` and `start.redact`), `start.remote_key`, Python's
//! `urlsplit` for the MCP URLs, and `tomllib.loads` for the Codex config.
use super::{py_space, J};
use careerbrew_workday::questions::{LocalRechecks, RecheckProvider};
pub(super) use careerbrew_workexec::gate::run_verify as probe;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// A blank sign-in setting disables the probe. Keep nonblank commands
/// intact so the usual command validation still sees control characters.
pub(crate) fn signin_probe(settings: &Value) -> Option<&str> {
    match settings.get("work_signin_probe") {
        None | Some(Value::Null) => Some(""),
        Some(Value::String(text)) if text.trim().is_empty() => Some(""),
        Some(Value::String(text)) => {
            probe_ok(text)?;
            Some(text)
        }
        Some(_) => None,
    }
}

/// A probe command this module runs as Python does: no control character
/// but a tab, splitting into at least one word. None refuses
/// (Python's `shlex` and `subprocess.run([])` differ from this reader there).
pub(crate) fn probe_ok(command: &str) -> Option<()> {
    // `editor_argv` splits as `shlex` does, letters outside ASCII included.
    if command
        .chars()
        .any(|c| (c < ' ' && c != '\t') || c == '\u{7f}')
    {
        return None;
    }
    let argv = careerbrew_vault::cli::editor_argv(command).ok()?;
    (!argv.is_empty()).then_some(())
}

/// The rechecks `end.morning` runs inside `day start`: the sign-in probe as
/// `start.probe`, and a review link or a plugin's command as the local
/// reader (no GitHub connector or plugin lives in a plan home).
pub(crate) struct StartRechecks;

impl RecheckProvider for StartRechecks {
    fn signin(&self, _root: &Path, command: &str) -> careerbrew_projects::Result<(bool, String)> {
        Ok(probe(command))
    }

    fn review_pr(
        &self,
        root: &Path,
        url: &str,
        deadline: Option<f64>,
    ) -> careerbrew_projects::Result<(String, String)> {
        LocalRechecks.review_pr(root, url, deadline)
    }

    fn may_run(&self, root: &Path, source: &str) -> careerbrew_projects::Result<bool> {
        LocalRechecks.may_run(root, source)
    }
}

/// `start.remote_key(top)`: origin's URL without scheme, user and `.git`.
pub(super) fn remote_key(top: &str) -> String {
    let (rc, url) = super::super::start::git(
        Path::new(top),
        &["config", "--get", "remote.origin.url"],
        10,
    );
    if rc != 0 || url.is_empty() {
        return String::new();
    }
    let mut url = url.trim_matches(py_space).to_owned();
    // `^[a-z+]+://`
    let scheme = url
        .bytes()
        .take_while(|b| b.is_ascii_lowercase() || *b == b'+')
        .count();
    if scheme > 0 && url[scheme..].starts_with("://") {
        url = url[scheme + 3..].to_owned();
    }
    // `^[^@/]+@`
    if let Some(at) = url.find(['@', '/']) {
        if at > 0 && url.as_bytes()[at] == b'@' {
            url = url[at + 1..].to_owned();
        }
    }
    // `^[^/]+:[^/]`: a `:` after one or more characters, before the first
    // `/` and followed by something; then the first `:` becomes `/`.
    let slash = url.find('/').unwrap_or(url.len());
    let b = url.as_bytes();
    if (1..slash).any(|i| b[i] == b':' && i + 1 < b.len() && b[i + 1] != b'/') {
        if let Some(colon) = url.find(':') {
            url.replace_range(colon..=colon, "/");
        }
    }
    let url = url.trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    url.to_lowercase()
}

/// Expand an absolute or home-relative checkout path as Python's Path does.
pub(crate) fn checkout_path(raw: &str, home: &Path) -> Option<String> {
    if raw.contains('\0') {
        return None;
    }
    let expanded = if raw == "~" {
        home.to_path_buf()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        home.join(rest.trim_start_matches('/'))
    } else if raw.starts_with('/') {
        PathBuf::from(raw)
    } else {
        return None;
    };
    let normalized: PathBuf = expanded.components().collect();
    if raw.starts_with("//") && !raw.starts_with("///") {
        return Some(format!("/{}", normalized.to_str()?));
    }
    normalized.to_str().map(str::to_owned)
}

/// One `re.sub(re.escape(path) + r"(?=$|[/\s,;:)\]'\"])(?:/[^\s,;)\]'\"]*)?",
/// label, text)`.
fn sub_path(text: &str, path: &str, label: &str) -> String {
    let stop = |c: char| py_space(c) || matches!(c, ',' | ';' | ')' | ']' | '\'' | '"');
    let mut out = String::new();
    let mut i = 0;
    while i <= text.len() {
        let rest = &text[i..];
        if let Some(after) = rest.strip_prefix(path) {
            let next = after.chars().next();
            if next.is_none_or(|c| c == '/' || c == ':' || stop(c)) {
                let mut end = path.len();
                if let Some(tail) = after.strip_prefix('/') {
                    end += 1 + tail.find(stop).unwrap_or(tail.len());
                }
                out.push_str(label);
                i += end;
                if end == 0 {
                    break;
                }
                continue;
            }
        }
        let Some(c) = rest.chars().next() else {
            break;
        };
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// `start.redact(obj, names)` over the labels, longest path first.
pub(super) fn redact(value: &J, names: &[(String, String)]) -> J {
    match value {
        J::S(text) => J::S(redact_paths(text, names)),
        J::L(items) => J::L(items.iter().map(|v| redact(v, names)).collect()),
        J::M(pairs) => J::M(pairs.iter().map(|(k, v)| (*k, redact(v, names))).collect()),
        other => other.clone(),
    }
}

pub(crate) fn redact_paths(text: &str, names: &[(String, String)]) -> String {
    let mut order: Vec<_> = names.iter().collect();
    order.sort_by_key(|(path, _)| std::cmp::Reverse(path.chars().count()));
    let mut text = text.to_owned();
    for (path, label) in order {
        if !path.is_empty() && text.contains(path.as_str()) {
            text = sub_path(&text, path, label);
        }
    }
    text
}

/// `str.partition(sep)`.
fn partition(text: &str, sep: char) -> (&str, bool, &str) {
    match text.split_once(sep) {
        Some((a, b)) => (a, true, b),
        None => (text, false, ""),
    }
}

/// `str.rpartition(sep)`.
fn rpartition(text: &str, sep: char) -> (&str, bool, &str) {
    match text.rsplit_once(sep) {
        Some((a, b)) => (a, true, b),
        None => ("", false, text),
    }
}

/// Python's `urlsplit` result: the parts `mcp_check` reads.
pub(super) struct Split {
    pub(super) scheme: String,
    netloc: String,
}

impl Split {
    fn hostinfo(&self) -> (&str, Option<&str>) {
        let (_, _, hostinfo) = rpartition(&self.netloc, '@');
        let (_, open, bracketed) = partition(hostinfo, '[');
        let (hostname, port) = if open {
            let (hostname, _, port) = partition(bracketed, ']');
            let (_, _, port) = partition(port, ':');
            (hostname, port)
        } else {
            let (hostname, _, port) = partition(hostinfo, ':');
            (hostname, port)
        };
        (hostname, (!port.is_empty()).then_some(port))
    }

    /// `.hostname`.
    pub(super) fn hostname(&self) -> Option<String> {
        let (hostname, _) = self.hostinfo();
        if hostname.is_empty() {
            return None;
        }
        let (name, percent, zone) = partition(hostname, '%');
        Some(format!(
            "{}{}{zone}",
            name.to_lowercase(),
            if percent { "%" } else { "" }
        ))
    }

    /// `.port`: Err is its `ValueError`.
    pub(super) fn port(&self) -> Result<Option<u32>, ()> {
        let Some(port) = self.hostinfo().1 else {
            return Ok(None);
        };
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(());
        }
        let digits = port.trim_start_matches('0');
        if digits.len() > 5 {
            return Err(());
        }
        let n: u32 = if digits.is_empty() {
            0
        } else {
            digits.parse().map_err(|_| ())?
        };
        if n > 65535 {
            return Err(());
        }
        Ok(Some(n))
    }

    /// `.username or .password` is truthy.
    pub(super) fn has_userinfo(&self) -> bool {
        let (userinfo, have, _) = rpartition(&self.netloc, '@');
        have && !userinfo.is_empty() && userinfo != ":"
    }
}

/// `_check_bracketed_host(hostname)`: Err is its `ValueError`; None
/// refuses a form Python's `ipaddress` reads differently (a `%` zone, an
/// embedded IPv4 part).
fn bracketed_host(hostname: &str) -> Option<Result<(), ()>> {
    if let Some(rest) = hostname.strip_prefix('v') {
        // `\Av[a-fA-F0-9]+\..+\Z`
        let hex = rest.bytes().take_while(u8::is_ascii_hexdigit).count();
        let ok = hex > 0 && rest[hex..].starts_with('.') && rest.len() > hex + 1;
        return Some(if ok { Ok(()) } else { Err(()) });
    }
    if !hostname.contains(':') {
        return Some(Err(())); // not IPv6; an IPv4 address cannot be in brackets
    }
    if hostname.contains(['%', '.']) {
        return None;
    }
    Some(
        hostname
            .parse::<std::net::Ipv6Addr>()
            .map(|_| ())
            .map_err(|_| ()),
    )
}

/// Python's `urllib.parse.urlsplit(url)`: Err is its `ValueError`. None
/// refuses a URL with a non-ASCII or control character.
pub(super) fn urlsplit(url: &str) -> Option<Result<Split, ()>> {
    if !url.is_ascii() || url.chars().any(|c| c < ' ' || c == '\u{7f}') {
        return None;
    }
    let mut url = url.trim_start_matches(' ');
    let mut scheme = String::new();
    if let Some(i) = url.find(':') {
        let head = &url[..i];
        if i > 0
            && url.as_bytes()[0].is_ascii_alphabetic()
            && head
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            scheme = head.to_ascii_lowercase();
            url = &url[i + 1..];
        }
    }
    let mut netloc = String::new();
    if let Some(rest) = url.strip_prefix("//") {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        netloc = rest[..end].to_owned();
        let (open, close) = (netloc.contains('['), netloc.contains(']'));
        if open != close {
            return Some(Err(()));
        }
        if open && close {
            let (_, _, host_port) = rpartition(&netloc, '@');
            let (before, open, bracketed) = partition(host_port, '[');
            let hostname = if open {
                if !before.is_empty() {
                    return Some(Err(()));
                }
                let (hostname, _, port) = partition(bracketed, ']');
                if !port.is_empty() && !port.starts_with(':') {
                    return Some(Err(()));
                }
                hostname
            } else {
                partition(host_port, ':').0
            };
            if let Err(()) = bracketed_host(hostname)? {
                return Some(Err(()));
            }
        }
    }
    Some(Ok(Split { scheme, netloc }))
}

/// `tomllib.loads(text)` as JSON: Err is its `ValueError`. None refuses a
/// text where TOML 1.1 (the `toml` crate) and 1.0 (`tomllib`) differ, or a
/// value JSON does not hold (a date or time, a float that is not finite).
pub(super) fn toml_loads(text: &str) -> Option<Result<Value, ()>> {
    if !text.is_ascii()
        || text
            .chars()
            .any(|c| (c < ' ' && c != '\t' && c != '\n') || c == '\u{7f}')
        || text.contains("\\e")
        || text.contains("\\x")
    {
        return None;
    }
    for line in text.split('\n') {
        if line.matches('{').count() > line.matches('}').count() {
            return None; // an inline table over more than one line
        }
        let mut rest = line;
        while let Some(at) = rest.find(',') {
            rest = &rest[at + 1..];
            if rest.trim_start_matches([' ', '\t']).starts_with('}') {
                return None; // a trailing comma in an inline table
            }
        }
    }
    let Ok(table) = text.parse::<toml::Table>() else {
        return Some(Err(()));
    };
    fn convert(value: &toml::Value) -> Option<Value> {
        Some(match value {
            toml::Value::String(text) => Value::String(text.clone()),
            toml::Value::Integer(n) => Value::from(*n),
            toml::Value::Float(f) => Value::Number(serde_json::Number::from_f64(*f)?),
            toml::Value::Boolean(b) => Value::Bool(*b),
            toml::Value::Datetime(_) => return None,
            toml::Value::Array(items) => {
                Value::Array(items.iter().map(convert).collect::<Option<_>>()?)
            }
            toml::Value::Table(table) => Value::Object(
                table
                    .iter()
                    .map(|(k, v)| Some((k.clone(), convert(v)?)))
                    .collect::<Option<Map<_, _>>>()?,
            ),
        })
    }
    let mut out = Map::new();
    for (key, value) in &table {
        out.insert(key.clone(), convert(value)?);
    }
    Some(Ok(Value::Object(out)))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Parts = (String, Option<String>, Option<u32>, bool);

    fn parts(url: &str) -> Option<Result<Parts, ()>> {
        Some(urlsplit(url)?.and_then(|s| {
            let port = s.port()?;
            Ok((s.scheme.clone(), s.hostname(), port, s.has_userinfo()))
        }))
    }

    #[test]
    fn urlsplit_follows_python() {
        assert_eq!(
            parts("http://[::1]:8080/mcp"),
            Some(Ok(("http".into(), Some("::1".into()), Some(8080), false)))
        );
        assert_eq!(
            parts("https://user:pw@GitHub.com/x"),
            Some(Ok(("https".into(), Some("github.com".into()), None, true)))
        );
        assert_eq!(parts("http://[::1/x"), Some(Err(())));
        assert_eq!(parts("http://[1.2.3.4]/"), Some(Err(())));
        assert_eq!(parts("http://localhost:99999/"), Some(Err(())));
        assert_eq!(parts("http://localhost:x/"), Some(Err(())));
        assert_eq!(parts("http://[2001:db8::1%en0]/"), None);
    }

    #[test]
    fn redact_follows_python() {
        let names = vec![("/a/b".to_owned(), "uses:x".to_owned())];
        let got = redact(&J::S("at /a/b/c, /a/bc and /a/b".into()), &names);
        assert!(matches!(got, J::S(t) if t == "at uses:x, /a/bc and uses:x"));
    }
}
