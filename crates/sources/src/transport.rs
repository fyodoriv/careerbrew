//! The work feed's HTTP transport (#1281): recorded fixtures under
//! `CAREERBREW_HTTP_FIXTURES`, or the network. It ports the request rules of
//! `connectors.http_json` and `msauth.py`: the host policy before each hop, no
//! token on a redirect to another address, and a time limit per source.

use crate::{http, proxy_send, Result, SourceError};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const PROXY_VARS: &[&str] = &[
    "http_proxy",
    "HTTP_PROXY",
    "https_proxy",
    "HTTPS_PROXY",
    "all_proxy",
    "ALL_PROXY",
];
/// The longest wait for `security` or `op` (a locked Keychain or a sign-in
/// prompt never answers), and for `scutil`.
const SECRET_TOOL_LIMIT: Duration = Duration::from_secs(60);
const SCUTIL_LIMIT: Duration = Duration::from_secs(5);
const LOGIN: &str = "https://login.microsoftonline.com";
const SCOPES: &str = "offline_access User.Read Calendars.ReadBasic Mail.ReadBasic";
/// Refresh a minute before the access token expires.
const EARLY_SECONDS: f64 = 60.0;

/// Where one read's answers come from.
#[derive(Clone, Debug)]
pub enum Transport {
    Recorded(PathBuf),
    Network { deadline: Option<Instant> },
}

impl Transport {
    /// Recorded when `CAREERBREW_HTTP_FIXTURES` is set and not empty.
    pub fn from_env() -> Self {
        match std::env::var_os("CAREERBREW_HTTP_FIXTURES") {
            Some(root) if !root.is_empty() => Self::Recorded(root.into()),
            _ => Self::Network { deadline: None },
        }
    }

    /// The same transport with a time limit that starts now. Recorded answers
    /// have none.
    pub fn within(&self, limit: Duration) -> Self {
        match self {
            Self::Recorded(root) => Self::Recorded(root.clone()),
            Self::Network { .. } => Self::Network {
                deadline: Some(Instant::now() + limit),
            },
        }
    }

    pub fn expired(&self) -> bool {
        matches!(self, Self::Network { deadline: Some(end) } if Instant::now() >= *end)
    }

    pub fn get_json(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
    ) -> Result<Value> {
        self.json(url, headers, allowed, false)
    }

    /// `get_json`, with the answer's text too: the value loses the key order.
    pub fn get_json_text(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
    ) -> Result<(Value, String)> {
        let body = self.body(url, headers, allowed, false)?;
        let value = serde_json::from_slice(&body)?;
        Ok((value, String::from_utf8_lossy(&body).into_owned()))
    }

    /// GET through the configured HTTPS proxy, with every redirect refused.
    pub fn get_json_no_redirect(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
    ) -> Result<Value> {
        if matches!(self, Self::Network { .. }) && http::parse_url(url)?.scheme != "https" {
            return Err(SourceError::connector("a review recheck needs HTTPS"));
        }
        self.get_json_once(url, headers, allowed)
    }

    /// One connector GET. Refuse redirects even on the loopback test server.
    pub fn get_json_once(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
    ) -> Result<Value> {
        self.json(url, headers, allowed, true)
    }

    fn json(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
        review: bool,
    ) -> Result<Value> {
        match self {
            Self::Recorded(root) => http::get_json(root, url, allowed),
            Self::Network { .. } => Ok(serde_json::from_slice(
                &self.body(url, headers, allowed, review)?,
            )?),
        }
    }

    fn body(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
        review: bool,
    ) -> Result<Vec<u8>> {
        match self {
            Self::Recorded(root) => {
                // `get_json` checks a recorded error status first.
                http::get_json(root, url, allowed)?;
                http::get_bytes(root, url, allowed)
            }
            Self::Network { deadline } => {
                let mut all = vec![("Accept", "application/json".to_owned())];
                for (name, value) in headers {
                    match all.iter_mut().find(|(have, _)| have == name) {
                        Some(slot) => slot.1 = value.clone(),
                        None => all.push((name, value.clone())),
                    }
                }
                let (code, reason, body) = request(
                    url, &all, None, *deadline, allowed, None, review, false, own_proxy, false,
                )?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(body)
            }
        }
    }

    /// Fetch a non-JSON response through the same host and redirect checks.
    pub fn get_bytes(&self, url: &str, allowed: Option<&[String]>) -> Result<Vec<u8>> {
        match self {
            Self::Recorded(root) => http::get_bytes(root, url, allowed),
            Self::Network { deadline } => {
                let (code, reason, body) = request(
                    url,
                    &[],
                    None,
                    *deadline,
                    allowed,
                    None,
                    false,
                    false,
                    own_proxy,
                    false,
                )?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(body)
            }
        }
    }

    /// `get_bytes` for a subscribed calendar link, which Python also reads
    /// over plain HTTP. No other request may.
    pub fn get_calendar(&self, url: &str, allowed: Option<&[String]>) -> Result<Vec<u8>> {
        match self {
            Self::Recorded(root) => http::get_bytes(root, url, allowed),
            // `urllib` limits each step of a link, not the whole read.
            Self::Network { .. } => {
                let (code, reason, body) = exchange(
                    url,
                    &[],
                    None,
                    None,
                    allowed,
                    None,
                    false,
                    true,
                    own_proxy,
                    false,
                    Limits::EachStep,
                )
                // `urllib` raises HTTPError for a redirect loop.
                .map_err(|error| match error.message.as_str() {
                    "too many redirects" => SourceError {
                        class: "HTTPError",
                        ..error
                    },
                    _ => error,
                })?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(body)
            }
        }
    }

    /// A public page, read under this `User-Agent` like `connectors.http_get`,
    /// with the proxy that `urllib` picks.
    pub fn get_page(&self, url: &str, agent: &str, allowed: Option<&[String]>) -> Result<Vec<u8>> {
        match self {
            Self::Recorded(root) => http::get_bytes(root, url, allowed),
            Self::Network { deadline } => {
                let headers = [("User-Agent", agent.to_owned())];
                let (code, reason, body) = request(
                    url, &headers, None, *deadline, allowed, None, false, false, page_proxy, false,
                )?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(body)
            }
        }
    }

    /// GET as `urllib` does: its proxy rule, plain HTTP included. For an
    /// address the user configured or saved, which Python reads this way.
    pub fn get_as_urllib(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
    ) -> Result<Vec<u8>> {
        self.follow_as_urllib(url, headers, allowed, 0)
    }

    fn follow_as_urllib(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
        hops: usize,
    ) -> Result<Vec<u8>> {
        match self {
            Self::Recorded(root) => http::get_bytes(root, url, allowed),
            Self::Network { deadline } => {
                let target = urllib_url(url);
                http::check_host(&target.clean, allowed)?;
                // A user name makes `urllib` fail only with no proxy to take it.
                if matches!(target.failure, None | Some("URLError")) {
                    if let Some(route) = raw_route(url) {
                        return self.through_route(&route, url, headers, allowed, *deadline, hops);
                    }
                }
                if let Some(class) = target.failure {
                    return Err(SourceError::new(class, "the address cannot be requested"));
                }
                // No route: the proxy stops `urllib`, or only Python reads it.
                urllib_stops(&target.clean)?;
                Err(SourceError::connector(PROXY_UNREAD))
            }
        }
    }

    /// One hop, read by this client so that a header keeps its bytes. A
    /// redirect picks its route again.
    fn through_route(
        &self,
        route: &proxy_send::Route,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
        deadline: Option<Instant>,
        hops: usize,
    ) -> Result<Vec<u8>> {
        // `urllib` sends a proxy the fragment too.
        let url = url.trim();
        let answer = proxy_send::get(route, url, headers, deadline).map_err(|error| {
            if deadline.is_some_and(|end| Instant::now() >= end) {
                timed_out()
            } else {
                error
            }
        })?;
        if (200..300).contains(&answer.code) {
            return Ok(answer.body);
        }
        let location = answer
            .location
            .filter(|_| matches!(answer.code, 301..=303 | 307 | 308));
        let Some(location) = location else {
            return Err(status_error(answer.code, &answer.reason));
        };
        let Some(next) = proxy_send::redirected(url, &location) else {
            let why = format!(
                "{} - Redirection to url '{location}' is not allowed",
                answer.reason
            );
            return Err(status_error(answer.code, &why));
        };
        if hops >= http::MAX_REDIRECTS {
            return Err(SourceError::connector("too many redirects").with_status(answer.code));
        }
        let mut names: Vec<String> = headers.iter().map(|(name, _)| (*name).to_owned()).collect();
        // `urllib`'s redirect policy counts the proxy's password as a secret.
        if route.login.is_some() || route.forwarded_login.is_some() {
            names.push("Proxy-Authorization".to_owned());
        }
        http::redirect(
            &urllib_url(url).clean,
            &urllib_url(&next).clean,
            &names,
            allowed,
        )
        .map_err(|error| error.with_status(answer.code))?;
        self.follow_as_urllib(&next, headers, allowed, hops + 1)
    }

    /// True when only Python can send this address: its proxy setting is one
    /// this client cannot read. A command asks before its first request.
    pub fn urllib_needs_python(&self, url: &str) -> bool {
        if !matches!(self, Self::Network { .. }) {
            return false;
        }
        let sent = before_fragment(url.trim());
        matches!(urllib_stops(sent), Err(error) if error.class == "ConnectorError")
    }

    /// `get_json` as `urllib` reads it (see `get_as_urllib`).
    pub fn get_json_as_urllib(
        &self,
        url: &str,
        headers: &[(&str, String)],
        allowed: Option<&[String]>,
    ) -> Result<Value> {
        if let Self::Recorded(root) = self {
            return http::get_json(root, before_fragment(url), allowed);
        }
        let mut all = vec![("Accept", "application/json".to_owned())];
        all.extend(headers.iter().cloned());
        Ok(serde_json::from_slice(
            &self.get_as_urllib(url, &all, allowed)?,
        )?)
    }

    /// Public link reads pin validated addresses and cannot use a proxy to
    /// resolve the remote host. Check this before starting a live cycle.
    pub fn public_page_requires_handoff(&self) -> bool {
        matches!(self, Self::Network { .. })
            && (system_proxy()
                || PROXY_VARS
                    .iter()
                    .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty())))
    }

    /// Read a public page without credentials. Each hop has its own checked
    /// addresses, and the socket connects only to those addresses.
    pub fn public_page(
        &self,
        url: &str,
        allowed: Option<&[String]>,
        max_bytes: usize,
        resolve: fn(&http::Url) -> Result<Vec<SocketAddr>>,
    ) -> Result<Vec<u8>> {
        match self {
            Self::Recorded(root) => http::get_bytes(root, url, allowed),
            Self::Network { deadline } => {
                if self.public_page_requires_handoff() {
                    return Err(SourceError::connector(
                        "the configured proxy needs the Python transport",
                    ));
                }
                let page = PublicPage { max_bytes, resolve };
                let headers = [(
                    "User-Agent",
                    "careerbrew/0.2 (live feed link summary)".into(),
                )];
                let (code, reason, bytes) = request(
                    url,
                    &headers,
                    None,
                    *deadline,
                    allowed,
                    Some(page),
                    false,
                    false,
                    own_proxy,
                    false,
                )?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(bytes)
            }
        }
    }

    /// Reject proxy settings this transport cannot use before reading a token.
    pub fn requires_proxy_handoff(&self) -> bool {
        matches!(self, Self::Network { .. })
            && (proxy_for("https", None).is_err() || proxy_for("http", None).is_err())
    }

    /// True when `post_json_as_urllib` cannot use the proxy that applies to
    /// this https `host:port`. `NO_PROXY` and the system exceptions apply.
    pub fn urllib_cannot_reach(&self, authority: &str) -> bool {
        matches!(self, Self::Network { .. }) && urllib_proxy("https", authority).is_err()
    }

    /// Why `get_page` and `post_stream_as_urllib` cannot use the proxy for
    /// this https `host:port`; None when they can.
    pub fn page_proxy_problem(&self, authority: &str) -> Option<ProxyProblem> {
        matches!(self, Self::Network { .. })
            .then(|| tunnel_for(authority).err())
            .flatten()
    }

    /// True when a proxy applies to this host, so this client would refuse
    /// it. A command checks this first and leaves such a run to Python.
    pub fn proxied(&self, host: &str) -> bool {
        let env = |name: &str| std::env::var(name).ok();
        matches!(self, Self::Network { .. }) && hands_over(&env, &system_proxy, host)
    }

    /// POST a JSON body and return the JSON answer. A POST follows no
    /// redirect, so any status outside 2xx is an error.
    pub fn post_json(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        allowed: Option<&[String]>,
    ) -> Result<Value> {
        let data = self.post_text(url, headers, &body.to_string(), allowed)?;
        Ok(serde_json::from_slice(&data)?)
    }

    /// `post_json` for a caller that writes the JSON text itself and reads
    /// the response bytes.
    pub fn post_text(
        &self,
        url: &str,
        headers: &[(&str, String)],
        text: &str,
        allowed: Option<&[String]>,
    ) -> Result<Vec<u8>> {
        self.post(url, headers, text, allowed, own_proxy, false)
    }

    /// `post_text` for the telemetry collector the owner names. Python sends
    /// to it over plain HTTP too, once the host policy allows the host.
    pub fn post_collector(
        &self,
        url: &str,
        headers: &[(&str, String)],
        text: &str,
        allowed: Option<&[String]>,
    ) -> Result<Vec<u8>> {
        self.post(url, headers, text, allowed, own_proxy, true)
    }

    /// A live POST whose reply is an event stream that may close without its
    /// last chunk: what arrived is kept.
    pub fn post_stream(
        &self,
        url: &str,
        headers: &[(&str, String)],
        text: &str,
        allowed: Option<&[String]>,
    ) -> Result<Vec<u8>> {
        self.stream(url, headers, text, allowed, own_proxy)
    }

    /// `post_stream` through the proxy `urllib` takes, as `page_proxy` reads it.
    pub fn post_stream_as_urllib(
        &self,
        url: &str,
        headers: &[(&str, String)],
        text: &str,
        allowed: Option<&[String]>,
    ) -> Result<Vec<u8>> {
        self.stream(url, headers, text, allowed, page_proxy)
    }

    fn stream(
        &self,
        url: &str,
        headers: &[(&str, String)],
        text: &str,
        allowed: Option<&[String]>,
        rule: ProxyRule,
    ) -> Result<Vec<u8>> {
        let Self::Network { deadline } = self else {
            return Err(SourceError::missing());
        };
        let mut all = vec![("Content-Type", "application/json".to_owned())];
        all.extend(headers.iter().cloned());
        let (code, reason, data) = request(
            url,
            &all,
            Some(text),
            *deadline,
            allowed,
            None,
            false,
            false,
            rule,
            true,
        )?;
        if !(200..300).contains(&code) {
            return Err(status_error(code, &reason));
        }
        Ok(data)
    }

    /// `post_json` through the proxy `urllib` takes: `ALL_PROXY` alone names
    /// no proxy for an https address, so the request goes direct.
    pub fn post_json_as_urllib(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
        allowed: Option<&[String]>,
    ) -> Result<Value> {
        let data = self.post(
            url,
            headers,
            &body.to_string(),
            allowed,
            urllib_proxy,
            false,
        )?;
        Ok(serde_json::from_slice(&data)?)
    }

    fn post(
        &self,
        url: &str,
        headers: &[(&str, String)],
        text: &str,
        allowed: Option<&[String]>,
        rule: ProxyRule,
        plain_http: bool,
    ) -> Result<Vec<u8>> {
        match self {
            Self::Recorded(root) => {
                let reply = http::posted(root, url, allowed)?;
                // A synthetic reply can require an exact JSON request. Never log the payload.
                if let Some(expected) = serde_json::from_slice::<Value>(&reply)
                    .ok()
                    .and_then(|mut value| value.get_mut("__expected_body").map(Value::take))
                {
                    if serde_json::from_str::<Value>(text).ok().as_ref() != Some(&expected) {
                        return Err(SourceError::value("unexpected recorded POST body"));
                    }
                }
                Ok(reply)
            }
            Self::Network { deadline } => {
                let mut all = vec![
                    ("Accept", "application/json".to_owned()),
                    ("Content-Type", "application/json".to_owned()),
                ];
                all.extend(headers.iter().cloned());
                let (code, reason, data) = request(
                    url,
                    &all,
                    Some(text),
                    *deadline,
                    allowed,
                    None,
                    false,
                    plain_http,
                    rule,
                    false,
                )?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(data)
            }
        }
    }

    /// POST a form for its status alone: a revocation (RFC 7009) answers 200
    /// with no body.
    pub fn post_form_status(
        &self,
        url: &str,
        fields: &[(&str, &str)],
        allowed: Option<&[String]>,
    ) -> Result<()> {
        http::check_host(url, allowed)?;
        let Self::Network { deadline } = self else {
            return Err(SourceError::missing());
        };
        let headers = [(
            "Content-Type",
            "application/x-www-form-urlencoded".to_owned(),
        )];
        let (code, reason, _) = request(
            url,
            &headers,
            Some(&form_query(fields)),
            *deadline,
            allowed,
            None,
            false,
            false,
            page_proxy,
            false,
        )?;
        if !(200..300).contains(&code) {
            return Err(status_error(code, &reason));
        }
        Ok(())
    }

    /// POST a form and return its JSON, an OAuth error answer (HTTP 400 or
    /// 401) included.
    pub fn post_form(
        &self,
        url: &str,
        fields: &[(&str, &str)],
        allowed: Option<&[String]>,
    ) -> Result<Value> {
        http::check_host(url, allowed)?;
        match self {
            Self::Recorded(root) => {
                let path = http::fixture_path(root, url, ".json")?;
                Ok(serde_json::from_slice(&std::fs::read(path)?)?)
            }
            Self::Network { deadline } => {
                let form = form_query(fields);
                let headers = [
                    ("Accept", "application/json".to_owned()),
                    (
                        "Content-Type",
                        "application/x-www-form-urlencoded".to_owned(),
                    ),
                ];
                let (code, reason, body) = request(
                    url,
                    &headers,
                    Some(&form),
                    *deadline,
                    allowed,
                    None,
                    false,
                    false,
                    page_proxy,
                    false,
                )?;
                if !(200..300).contains(&code) && code != 400 && code != 401 {
                    return Err(status_error(code, &reason));
                }
                serde_json::from_slice(&body).map_err(|_| {
                    SourceError::connector(format!(
                        "outlook: Microsoft sign-in answered HTTP {code}, not JSON (fix: check a proxy or captive portal, then try again)"
                    ))
                })
            }
        }
    }
}

/// The fields as a form body or a query.
pub fn form_query(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(key, value)| format!("{key}={}", form_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn form_encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b' ' => "+".to_owned(),
            b'_' | b'.' | b'-' | b'~' => char::from(byte).to_string(),
            _ if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// An address as `urllib` sends it.
pub struct UrllibUrl {
    /// What is requested: no fragment. After a failure, the origin only.
    pub clean: String,
    /// The class of the error `urllib` raises before it sends anything.
    pub failure: Option<&'static str>,
}

/// The address without its fragment, which `urllib` cuts at the last `#`.
pub(crate) fn before_fragment(url: &str) -> &str {
    url.rsplit_once('#').map_or(url, |(before, _)| before)
}

/// `urllib.request.Request` and `http.client` over one address: the fragment
/// is dropped, a space or control character is `InvalidURL`, a path or query
/// outside ASCII is `UnicodeEncodeError`, and a user name stays part of the
/// host name, which then resolves to nothing (`URLError`).
pub fn urllib_url(url: &str) -> UrllibUrl {
    let url = url.trim();
    let url = before_fragment(url);
    let Some((scheme, rest)) = url.split_once("://") else {
        return UrllibUrl {
            clean: url.to_owned(),
            failure: None,
        };
    };
    let (authority, selector) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let failure = if selector.chars().any(|c| c <= ' ' || c == '\u{7f}') {
        Some("InvalidURL")
    } else if !selector.is_ascii() {
        Some("UnicodeEncodeError")
    } else if authority.contains('@') {
        Some("URLError")
    } else {
        None
    };
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let slash = if selector.starts_with('/') { "" } else { "/" };
    let clean = match failure {
        Some(_) => format!("{scheme}://{host}/"),
        None if selector.is_empty() => format!("{scheme}://{host}"),
        // A `\` is sent as it is, and the URL parser reads it as `/`.
        None => format!("{scheme}://{host}{slash}{}", selector.replace('\\', "%5C")),
    };
    UrllibUrl { clean, failure }
}

fn status_error(code: u16, reason: &str) -> SourceError {
    SourceError {
        class: "HTTPError",
        message: format!("HTTP Error {code}: {reason}"),
        status: Some(code),
        retry_after_seconds: None,
    }
}

fn timed_out() -> SourceError {
    SourceError::new("TimeoutError", "source read timed out")
}

/// True when `NO_PROXY` names the host: `*`, the host itself, or a domain
/// above it.
fn bypassed(env: &dyn Fn(&str) -> Option<String>, authority: &str) -> bool {
    let authority = authority.to_lowercase();
    let authority = authority.as_str();
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| !port.is_empty() && port.bytes().all(|c| c.is_ascii_digit()))
        .map_or(authority, |(host, _)| host);
    let no_proxy = env("no_proxy").or_else(|| env("NO_PROXY"));
    let Some(list) = no_proxy else {
        return false;
    };
    if list == "*" {
        return true;
    }
    list.split(',').map(str::trim).any(|entry| {
        let entry = entry.trim_start_matches('.').to_lowercase();
        if entry.is_empty() {
            return false;
        }
        let matches = |name: &str| {
            name == entry
                || name
                    .strip_suffix(&entry)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        };
        matches(host) || matches(authority)
    })
}

/// A macOS `ExceptionsList` pattern as CPython's `fnmatch` reads it, without
/// regard to case. Err for a pattern that cannot be evaluated.
fn pattern(entry: &str) -> std::result::Result<regex::Regex, ()> {
    let mut out = String::from("(?is)^");
    let mut rest = entry;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            '[' => {
                // A `]` right after `[` or `[!` belongs to the class.
                let negated = rest.starts_with('!');
                let body = &rest[usize::from(negated)..];
                let first = usize::from(body.starts_with(']'));
                match body[first..].find(']') {
                    Some(end) => {
                        out.push('[');
                        if negated {
                            out.push('^');
                        }
                        for member in body[..first + end].chars() {
                            if matches!(member, '\\' | '[' | ']' | '^' | '&' | '~') {
                                out.push('\\');
                            }
                            out.push(member);
                        }
                        out.push(']');
                        rest = &body[first + end + 1..];
                    }
                    None => out.push_str("\\["),
                }
            }
            c => out.push_str(&regex::escape(c.encode_utf8(&mut [0; 4]))),
        }
    }
    out.push('$');
    regex::Regex::new(&out).map_err(|_| ())
}

/// An address range such as `10.0.0.0/8` or `169.254/16`, as CPython reads
/// it: (first address, prefix length). None for a name pattern.
fn address_range(entry: &str) -> Option<(u128, u64)> {
    let numbers = entry
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .next()?;
    let mut parts = Vec::new();
    for part in numbers.split('.') {
        if part.is_empty() {
            break;
        }
        parts.push(part.parse::<u64>().unwrap_or(u64::MAX));
    }
    if parts.is_empty() {
        return None;
    }
    let dotted = parts.len() as u64;
    let length = entry[numbers.len()..]
        .strip_prefix('/')
        .map(|tail| {
            tail.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .filter(|digits| !digits.is_empty())
        .map_or(8 * dotted, |digits| digits.parse().unwrap_or(u64::MAX));
    parts.resize(4, 0);
    let base = parts
        .iter()
        .zip([24, 16, 8, 0])
        .fold(0u128, |all, (part, shift)| {
            all | (u128::from(*part) << shift)
        });
    Some((base, length))
}

/// True when the system exceptions name the host, as CPython's
/// `_proxy_bypass_macosx_sysconf` decides it. A name pattern is also tried
/// without the port, so an internal name never reaches the proxy.
fn excepted(exceptions: &[(Option<(u128, u64)>, regex::Regex)], authority: &str) -> bool {
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|c| c.is_ascii_digit()))
        .map_or(authority, |(host, _)| host);
    let address = host
        .parse::<std::net::Ipv4Addr>()
        .ok()
        .map(|ip| u128::from(u32::from(ip)));
    exceptions
        .iter()
        .any(|(range, name)| match (range, address) {
            (Some((base, length)), Some(ip)) => {
                *length <= 32 && (ip >> (32 - length)) == (base >> (32 - length))
            }
            _ => name.is_match(host) || name.is_match(authority),
        })
}

/// The server and port that the system settings give a `kind` request, as
/// printed. None when they turn no proxy on for it, or except the target.
#[allow(clippy::type_complexity)]
fn system_entry<'a>(
    settings: &'a str,
    kind: &str,
    target: Option<&str>,
) -> std::result::Result<Option<(Option<&'a str>, Option<&'a str>)>, ()> {
    let field = |key: String| {
        settings.lines().find_map(|line| {
            let (name, value) = line.trim().split_once(" : ")?;
            (name == key).then_some(value)
        })
    };
    // `urllib` reads no automatic configuration file, so it goes direct.
    if field(format!("{kind}Enable")) != Some("1") {
        return Ok(None);
    }
    // Every entry is read before any host is checked, so an unusable one
    // shows before the first write.
    let exceptions = settings
        .split_once("ExceptionsList : <array> {")
        .and_then(|(_, array)| array.split_once('}'))
        .map_or("", |(array, _)| array)
        .lines()
        .filter_map(|line| line.trim().split_once(" : "))
        .filter(|(_, entry)| !entry.is_empty())
        .map(|(_, entry)| Ok((address_range(entry), pattern(entry)?)))
        .collect::<std::result::Result<Vec<_>, ()>>()?;
    let simple = field("ExcludeSimpleHostnames".to_owned()) == Some("1");
    if target.is_some_and(|authority| {
        let host = authority.split(':').next().unwrap_or(authority);
        excepted(&exceptions, authority) || (simple && !host.contains('.'))
    }) {
        return Ok(None);
    }
    Ok(Some((
        field(format!("{kind}Proxy")),
        field(format!("{kind}Port")),
    )))
}

/// The system settings as `urllib` reads them for an https page: `_scproxy`
/// gives `http://server`, with the port when the settings have one.
fn system_tunnel(
    settings: &str,
    authority: &str,
) -> std::result::Result<Option<String>, ProxyProblem> {
    let found = system_entry(settings, "HTTPS", Some(authority));
    let Some((Some(server), port)) = found.map_err(|()| ProxyProblem::Unknown)? else {
        return Ok(None);
    };
    let port = port.map_or_else(String::new, |port| format!(":{port}"));
    tunnel_address(&format!("http://{server}{port}"), 443)
        .map(Some)
        .map_err(|problem| match problem {
            ProxyProblem::Stops(_) => ProxyProblem::Stops("the system proxy settings".to_owned()),
            other => other,
        })
}

/// The one proxy rule of this transport, as `urllib` picks a proxy. The
/// environment decides when it names any proxy setting, else the macOS system
/// settings do. `target` is the request's authority; None checks only that the
/// settings can be used. A setting this client cannot use is an error, so the
/// caller hands over or stops before any request.
fn proxy_rule(
    scheme: &str,
    target: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
    system: &dyn Fn() -> std::result::Result<String, ()>,
) -> std::result::Result<Option<String>, ()> {
    let set = |lower: &str, upper: &str| {
        env(lower)
            .or_else(|| env(upper))
            .filter(|value| !value.is_empty())
    };
    // `urllib` drops an empty variable, so it does not count as a setting.
    let configured = [
        ("http_proxy", "HTTP_PROXY"),
        ("https_proxy", "HTTPS_PROXY"),
        ("all_proxy", "ALL_PROXY"),
        ("no_proxy", "NO_PROXY"),
    ]
    .iter()
    .any(|(lower, upper)| set(lower, upper).is_some());
    let value = if configured {
        if target.is_some_and(|authority| bypassed(env, authority)) {
            return Ok(None);
        }
        let value = if scheme == "https" {
            set("https_proxy", "HTTPS_PROXY")
        } else if env("REQUEST_METHOD").is_some() {
            // urllib ignores uppercase HTTP_PROXY in a CGI environment.
            env("http_proxy").filter(|value| !value.is_empty())
        } else {
            set("http_proxy", "HTTP_PROXY")
        };
        match value {
            Some(value) => value,
            // ALL_PROXY alone is not a setting this client can follow.
            None if set("all_proxy", "ALL_PROXY").is_some() => return Err(()),
            None => return Ok(None),
        }
    } else {
        let settings = system()?;
        let kind = if scheme == "https" { "HTTPS" } else { "HTTP" };
        let Some((server, port)) = system_entry(&settings, kind, target)? else {
            return Ok(None);
        };
        let server = server.ok_or(())?;
        let port = port.and_then(|value| value.parse::<u16>().ok()).ok_or(())?;
        format!("http://{server}:{port}")
    };
    // A bare `host:port` is an HTTP proxy, as `urllib` reads it.
    let authority = value.strip_prefix("http://").unwrap_or(&value);
    if authority.contains("://") {
        return Err(());
    }
    let proxy_host = if let Some((credentials, host)) = authority.rsplit_once('@') {
        let (user, password) = credentials.split_once(':').ok_or(())?;
        let plain = |text: &str| {
            !text.is_empty()
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
        };
        // ureq sends the proxy credentials only with CONNECT.
        if scheme != "https" || !plain(user) || !plain(password) {
            return Err(());
        }
        host
    } else {
        authority
    };
    // An empty port is no port, as `urllib` reads it.
    let named = proxy_host.strip_suffix(':').unwrap_or(proxy_host);
    let url = http::parse_url(&format!("http://{named}")).map_err(|_| ())?;
    if url.scheme != "http"
        || url.path != "/"
        || !url
            .host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    {
        return Err(());
    }
    // With no port, `urllib` uses the port of the request's scheme, while
    // `ureq` would use 80.
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    let port = if scheme == "https" { 443 } else { 80 };
    Ok(Some(
        match proxy_host.trim_end_matches('/').rsplit_once(':') {
            Some((_, given)) if !given.is_empty() => format!("http://{authority}"),
            _ => format!("http://{}:{port}", authority.trim_end_matches(':')),
        },
    ))
}

/// True for proxy variables that `proxy_rule` reads another way than
/// `urllib`, which takes every `*_proxy` name in any case: a mixed-case name of
/// a setting used here, or only other names while the system has a proxy.
fn odd_proxy_names(set: &[String], system: &dyn Fn() -> bool) -> bool {
    let used = ["http_proxy", "https_proxy", "all_proxy", "no_proxy"];
    let (mut known, mut other) = (false, false);
    for name in set {
        let lower = name.to_ascii_lowercase();
        if used.contains(&lower.as_str()) {
            if *name != lower && *name != lower.to_ascii_uppercase() {
                return true;
            }
            known = true;
        } else if lower.ends_with("_proxy") {
            other = true;
        }
    }
    other && !known && system()
}

/// `odd_proxy_names` over this process and this machine.
fn odd_environment() -> bool {
    let set: Vec<String> = std::env::vars_os()
        .filter(|(_, value)| !value.is_empty())
        .filter_map(|(name, _)| name.into_string().ok())
        .collect();
    odd_proxy_names(&set, &system_proxy)
}

/// `proxy_rule` over this process and this machine.
fn proxy_for(scheme: &str, target: Option<&str>) -> std::result::Result<Option<ureq::Proxy>, ()> {
    if PROXY_VARS
        .iter()
        .chain(&["no_proxy", "NO_PROXY"])
        .any(|name| std::env::var_os(name).is_some_and(|value| value.to_str().is_none()))
        || odd_environment()
    {
        return Err(());
    }
    let env = |name: &str| std::env::var(name).ok();
    proxy_rule(scheme, target, &env, &system_settings)?
        .map(|address| ureq::Proxy::new(address).map_err(|_| ()))
        .transpose()
}

/// `proxy_for` as `urllib` reads `ALL_PROXY`: it registers only an `all`
/// handler for it, so with no variable for this scheme the request goes direct.
fn urllib_proxy(scheme: &str, authority: &str) -> std::result::Result<Option<ureq::Proxy>, ()> {
    if !odd_environment() && all_proxy_only(scheme, &|name| std::env::var(name).ok()) {
        return Ok(None);
    }
    proxy_for(scheme, Some(authority))
}

fn all_proxy_only(scheme: &str, env: &dyn Fn(&str) -> Option<String>) -> bool {
    let set = |name: String| {
        env(&name)
            .or_else(|| env(&name.to_ascii_uppercase()))
            .is_some_and(|value| !value.is_empty())
    };
    set("all_proxy".to_owned()) && !set(format!("{scheme}_proxy"))
}

/// The proxy rule of one request: (scheme, authority).
type ProxyRule = fn(&str, &str) -> std::result::Result<Option<ureq::Proxy>, ()>;

fn own_proxy(scheme: &str, authority: &str) -> std::result::Result<Option<ureq::Proxy>, ()> {
    proxy_for(scheme, Some(authority))
}

/// `urllib` as it reads a page: an https request goes by `tunnel_rule`. A
/// plain request whose proxy asks for a password is not sent from here.
fn page_proxy(scheme: &str, authority: &str) -> std::result::Result<Option<ureq::Proxy>, ()> {
    let signs_in = |route: PlainRoute| route.is_some_and(|(_, login)| login.is_some());
    if scheme != "https" && plain_route(authority).is_ok_and(signs_in) {
        return Err(());
    }
    if scheme != "https" {
        let route = plain_route(authority).map_err(|_| ())?;
        return route
            .map(|(address, _)| ureq::Proxy::new(address).map_err(|_| ()))
            .transpose();
    }
    tunnel_for(authority)
        .map_err(|_| ())?
        .map(|address| ureq::Proxy::new(address).map_err(|_| ()))
        .transpose()
}

const PROXY_UNREAD: &str =
    "careerbrew cannot read this proxy setting; set HTTPS_PROXY or HTTP_PROXY to http://host:port.";

/// True only when the HTTP request goes to a loopback proxy. Resolve the
/// actual route so a NO_PROXY match cannot authorize a direct connection.
pub fn via_loopback_proxy(url: &str) -> bool {
    // Preflight must not start a command to discover system proxies.
    ["http_proxy", "HTTP_PROXY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
        && http::parse_url(url).is_ok_and(|parsed| parsed.scheme == "http")
        && raw_route(url).is_some_and(|route| {
            !route.direct
                && route.tunnel.is_none()
                && route
                    .server
                    .parse::<SocketAddr>()
                    .is_ok_and(|peer| peer.ip().is_loopback())
        })
}

/// The route `urllib` takes to an address, for `proxy_send`. The user name
/// stays in the host that `NO_PROXY` is matched against, as in `urllib`.
/// None when a proxy setting stops it, or only Python reads it.
fn raw_route(url: &str) -> Option<proxy_send::Route> {
    let url = url.trim();
    let url = before_fragment(url);
    let (scheme, rest) = url.split_once("://")?;
    let netloc = rest.split(['/', '?', '#']).next()?;
    // `NO_PROXY` is matched against the decoded host.
    let authority = unquoted(netloc).to_lowercase();
    let named = netloc.contains('@');
    let https = scheme.eq_ignore_ascii_case("https");
    let (address, login, tls) = if https {
        match tunnel_for(&authority).ok()? {
            Some(address) => {
                let (address, login) = split_login(&address);
                (address, login, false)
            }
            None => return direct_route(netloc, https, named),
        }
    } else {
        match plain_route(&authority) {
            Ok(Some((address, login))) => (address, login, false),
            Ok(None) => return direct_route(netloc, https, named),
            Err(PlainProblem::Tls(value)) => {
                let (address, login) = split_login(&tunnel_address(&value, 443).ok()?);
                if let Some(outer) = proxy_tunnel(&value).ok()? {
                    let (peer, credentials) = split_login(&outer);
                    return Some(proxy_send::Route {
                        server: peer.strip_prefix("http://")?.to_owned(),
                        login: credentials,
                        tls: false,
                        direct: false,
                        tunnel: Some(address.strip_prefix("http://")?.to_owned()),
                        forwarded_login: login,
                    });
                }
                (address, login, true)
            }
            Err(_) => return None,
        }
    };
    let server = address.strip_prefix("http://").unwrap_or(&address);
    Some(proxy_send::Route {
        forwarded_login: None,
        server: server.trim_end_matches('/').to_owned(),
        tls,
        login,
        direct: false,
        tunnel: (https && !named).then(|| netloc.to_owned()),
    })
}

/// `urllib` decodes `%xx` in a host, and its socket sends a host outside
/// ASCII by its IDNA name (`odd_host`).
pub(crate) fn decodes_host(url: &str) -> bool {
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = netloc.rsplit_once('@').map_or(netloc, |(_, host)| host);
    host.contains('%') || !host.is_ascii()
}

/// No proxy takes this address. With a user name `urllib` reaches no host.
fn direct_route(netloc: &str, https: bool, named: bool) -> Option<proxy_send::Route> {
    if named {
        return None;
    }
    // An empty port is the default one.
    let netloc = netloc.strip_suffix(':').unwrap_or(netloc);
    let port = if netloc.rfind(':') > netloc.rfind(']') {
        ""
    } else if https {
        ":443"
    } else {
        ":80"
    };
    Some(proxy_send::Route {
        forwarded_login: None,
        server: format!("{netloc}{port}"),
        tls: https,
        login: None,
        direct: true,
        tunnel: None,
    })
}

/// `urllib` picks a proxy for an `https://` proxy too: it then tunnels to it
/// through the proxy selected for the inner server.
fn proxy_tunnel(setting: &str) -> std::result::Result<Option<String>, ProxyProblem> {
    let rest = setting.split_once("://").map_or(setting, |(_, rest)| rest);
    let netloc = rest.split('/').next().unwrap_or_default();
    let netloc = netloc.rsplit_once('@').map_or(netloc, |(_, host)| host);
    tunnel_for(&netloc.to_ascii_lowercase())
}

/// The address and the `user:password` of a `tunnel_address`.
fn split_login(address: &str) -> (String, Option<String>) {
    let rest = address.strip_prefix("http://").unwrap_or(address);
    match rest.rsplit_once('@') {
        Some((login, server)) => (format!("http://{server}"), Some(login.to_owned())),
        None => (address.to_owned(), None),
    }
}

/// Stop as `urllib` stops on the proxy of this address, before any request.
fn urllib_stops(url: &str) -> Result<()> {
    let Some((scheme, rest)) = url.split_once("://") else {
        return Ok(());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = unquoted(authority).to_lowercase();
    let problem = |problem| match problem {
        ProxyProblem::Stops(_) => SourceError::new("InvalidURL", "the proxy port is no number"),
        ProxyProblem::NoRequest => SourceError::new("ValueError", "the proxy has no address"),
        ProxyProblem::Unknown | ProxyProblem::SystemRead => SourceError::connector(PROXY_UNREAD),
        ProxyProblem::Unreachable => SourceError::new(
            "URLError",
            "<urlopen error the proxy setting names no server>",
        ),
    };
    if scheme.eq_ignore_ascii_case("https") {
        tunnel_for(&authority).map_err(problem)?;
        return Ok(());
    }
    let route = match plain_route(&authority) {
        // `proxy_send` speaks to this one.
        Err(PlainProblem::Tls(value)) => {
            tunnel_address(&value, 443).map_err(problem)?;
            proxy_tunnel(&value).map_err(problem)?;
            return Ok(());
        }
        other => other,
    };
    route.map_err(|why| match why {
        PlainProblem::Scheme(kind) => SourceError::new(
            "URLError",
            format!("<urlopen error unknown url type: {kind}>"),
        ),
        PlainProblem::Tls(_) => SourceError::connector(PROXY_UNREAD),
        PlainProblem::Other(other) => problem(other),
    })?;
    Ok(())
}

/// Why a plain request has no route here.
#[derive(Debug, PartialEq, Eq)]
enum PlainProblem {
    /// A proxy of another kind, such as `socks5://`: `urllib` opens no URL.
    Scheme(String),
    /// `urllib` speaks TLS to this proxy and sends it the request; the text
    /// is the setting.
    Tls(String),
    Other(ProxyProblem),
}

/// A proxy address, and the `user:password` it takes.
type PlainRoute = Option<(String, Option<String>)>;

/// The proxy of a plain request to this `host:port`.
fn plain_route(authority: &str) -> std::result::Result<PlainRoute, PlainProblem> {
    let env = proxy_variables(std::env::vars_os()).map_err(PlainProblem::Other)?;
    if env.iter().all(|(_, value)| value.is_empty()) {
        // The system settings hold no login and no scheme.
        let read = |name: &str| std::env::var(name).ok();
        let address = proxy_rule("http", Some(authority), &read, &system_settings)
            .map_err(|()| PlainProblem::Other(ProxyProblem::Unknown))?;
        return Ok(address.map(|address| (address, None)));
    }
    plain_rule(
        &env,
        std::env::var_os("REQUEST_METHOD").is_some(),
        authority,
    )
}

fn plain_rule(
    env: &[(String, String)],
    cgi: bool,
    authority: &str,
) -> std::result::Result<PlainRoute, PlainProblem> {
    let mut set = environment_proxies(env);
    if cgi
        && !env
            .iter()
            .any(|(name, value)| name == "http_proxy" && !value.is_empty())
    {
        // `urllib` ignores `HTTP_PROXY` in a CGI environment.
        set.remove("http");
    }
    let Some((_, value)) = set.get("http") else {
        return Ok(None);
    };
    let skipped = |name: &str| {
        (name == "no_proxy")
            .then(|| set.get("no").map(|(_, value)| (*value).clone()))
            .flatten()
    };
    if bypassed(&skipped, authority) {
        return Ok(None);
    }
    if let Some((scheme, _)) = value.split_once("://") {
        if scheme.eq_ignore_ascii_case("https") {
            return Err(PlainProblem::Tls((*value).clone()));
        }
        if !scheme.eq_ignore_ascii_case("http") {
            return Err(PlainProblem::Scheme(scheme.to_ascii_lowercase()));
        }
    }
    let address = tunnel_address(value, 80).map_err(PlainProblem::Other)?;
    let rest = address.strip_prefix("http://").unwrap_or(&address);
    Ok(Some(match rest.rsplit_once('@') {
        Some((login, server)) => (format!("http://{server}"), Some(login.to_owned())),
        None => (address.clone(), None),
    }))
}

/// Validate checkup's environment before either collection or refresh can send.
/// Only return schema labels, never the configured address or credentials.
pub fn checkup_proxy_error() -> Option<(String, &'static str, &'static str)> {
    proxy_error(std::env::vars_os(), system_settings)
}

fn proxy_error(
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    system: impl FnOnce() -> std::result::Result<String, ()>,
) -> Option<(String, &'static str, &'static str)> {
    let mut configured = false;
    for (key, value) in vars {
        let Ok(name) = key.into_string() else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with("_proxy") {
            continue;
        }
        configured |= !value.is_empty();
        if !matches!(
            lower.as_str(),
            "http_proxy" | "https_proxy" | "all_proxy" | "no_proxy"
        ) {
            continue;
        }
        let Some(value) = value.to_str() else {
            return Some((
                name,
                "the proxy setting is not UTF-8",
                "write the setting as UTF-8",
            ));
        };
        if lower == "no_proxy" {
            continue;
        }
        let rest = value.split_once("://").map_or(value, |(_, rest)| rest);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        if let Some((_, port)) = host.rsplit_once(':') {
            let port = unquoted(port);
            if !port.contains(']') && port.chars().any(|c| !c.is_ascii() && c.is_numeric()) {
                return Some((
                    name,
                    "the proxy port contains non-ASCII digits",
                    "write the port with digits 0 to 9",
                ));
            }
        }
    }
    (!configured && system().is_err()).then(|| {
        (
            "macOS proxy settings".to_owned(),
            "cannot read the system proxy",
            "set HTTP_PROXY and HTTPS_PROXY to your proxy address",
        )
    })
}

/// `tunnel_rule` over this process and this machine.
fn tunnel_for(authority: &str) -> std::result::Result<Option<String>, ProxyProblem> {
    let env = proxy_variables(std::env::vars_os())?;
    tunnel_rule(&env, &system_settings, authority)
}

/// The `*_proxy` variables. Only the three that a page reads must be
/// UTF-8: another one counts as set, whatever its bytes are.
fn proxy_variables(
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> std::result::Result<Vec<(String, String)>, ProxyProblem> {
    let mut env = Vec::new();
    for (name, value) in vars {
        let Ok(name) = name.into_string() else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with("_proxy") {
            continue;
        }
        let value = if matches!(lower.as_str(), "http_proxy" | "https_proxy" | "no_proxy") {
            value.into_string().map_err(|_| ProxyProblem::Unknown)?
        } else {
            value.to_string_lossy().into_owned()
        };
        env.push((name, value));
    }
    Ok(env)
}

/// Why a proxy setting cannot be used for a page.
#[derive(Debug, PartialEq, Eq)]
pub enum ProxyProblem {
    /// `urllib` stops the whole command on this setting.
    Stops(String),
    /// `urllib` raises a `ValueError` for each request, so no page answers.
    NoRequest,
    /// The setting names no server, so no request of `urllib` gets one.
    Unreachable,
    /// A form this client does not read as `urllib` does.
    Unknown,
    /// Both attempts to read the machine settings failed.
    SystemRead,
}

/// The proxies the variables name, by scheme, each with its variable.
fn environment_proxies(
    env: &[(String, String)],
) -> std::collections::BTreeMap<String, (&String, &String)> {
    // `getproxies_environment`: any case, then the lower-case names win, and
    // an empty lower-case name removes the setting.
    let mut set = std::collections::BTreeMap::new();
    for (name, value) in env.iter().filter(|(_, value)| !value.is_empty()) {
        let lower = name.to_ascii_lowercase();
        if let Some(scheme) = lower.strip_suffix("_proxy") {
            set.insert(scheme.to_owned(), (name, value));
        }
    }
    for (name, value) in env {
        if let Some(scheme) = name.strip_suffix("_proxy") {
            let scheme = scheme.to_ascii_lowercase();
            if value.is_empty() {
                set.remove(&scheme);
            } else {
                set.insert(scheme, (name, value));
            }
        }
    }
    set
}

/// The proxy `urllib` uses for an https address, from the `*_proxy`
/// variables or, with none, the system settings. `urllib` sends CONNECT to
/// the proxy's host whatever its scheme says, so `socks5://host:port` is
/// read as that address too, and a real SOCKS server then answers no page,
/// as in Python.
fn tunnel_rule(
    env: &[(String, String)],
    system: &dyn Fn() -> std::result::Result<String, ()>,
    authority: &str,
) -> std::result::Result<Option<String>, ProxyProblem> {
    let set = environment_proxies(env);
    if set.is_empty() {
        // A failed read leaves the route unknown. Only a successful read
        // can establish that a direct request is allowed.
        return system_tunnel(&system().map_err(|()| ProxyProblem::SystemRead)?, authority);
    }
    let no_proxy = |name: &str| {
        (name == "no_proxy")
            .then(|| set.get("no").map(|(_, value)| (*value).clone()))
            .flatten()
    };
    let Some((name, value)) = set.get("https") else {
        return Ok(None);
    };
    let address = tunnel_address(value, 443);
    // `urllib` parses the value before it looks at `NO_PROXY`, and reads the
    // port only after.
    if address == Err(ProxyProblem::NoRequest) {
        return Err(ProxyProblem::NoRequest);
    }
    if bypassed(&no_proxy, authority) {
        return Ok(None);
    }
    address.map(Some).map_err(|problem| match problem {
        ProxyProblem::Stops(_) => ProxyProblem::Stops((*name).clone()),
        other => other,
    })
}

/// `urllib`'s `_parse_proxy` and `http.client`'s host and port, written as
/// an HTTP proxy address.
fn tunnel_address(value: &str, unnamed: u16) -> std::result::Result<String, ProxyProblem> {
    let authority = match value.split_once(':') {
        Some((scheme, rest))
            if !scheme.is_empty() && !scheme.contains('/') && rest.starts_with('/') =>
        {
            // "proxy URL with no authority".
            let rest = rest.strip_prefix("//").ok_or(ProxyProblem::NoRequest)?;
            let from = rest.find('@').unwrap_or(0);
            let end = rest[from..].find('/').map_or(rest.len(), |at| from + at);
            &rest[..end]
        }
        _ => value,
    };
    let (credentials, host) = match authority.rsplit_once('@') {
        Some((credentials, host)) => (Some(credentials), host),
        None => (None, authority),
    };
    let host = unquoted(host);
    let bracket = host.rfind(']').unwrap_or(0);
    let (server, port) = match host.rfind(':') {
        Some(at) if at >= bracket => (&host[..at], &host[at + 1..]),
        _ => (host.as_str(), ""),
    };
    let port = if port.is_empty() {
        unnamed
    } else {
        // `int` reads the digits of any script.
        let port: String = port
            .chars()
            .map(|c| {
                careerbrew_policy::text::decimal_value(c)
                    .and_then(|digit| char::from_digit(digit, 10))
                    .unwrap_or(c)
            })
            .collect();
        python_int(&port).parse::<u16>().map_err(|_| {
            // `int` also reads signs, spaces and `_`; any other character
            // is `http.client.InvalidURL`, which no caller catches.
            if port
                .chars()
                .all(|c| c.is_ascii_digit() || " +-_".contains(c))
            {
                ProxyProblem::Unreachable
            } else {
                ProxyProblem::Stops(String::new())
            }
        })?
    };
    // `http.client` takes the brackets off, and `getaddrinfo` reads what is
    // left: an IPv6 address with or without them, and its zone.
    let inner = server
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'));
    let name = inner.unwrap_or(server);
    let (address, zone) = match name.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (name, None),
    };
    // `ureq` splits a proxy address at its first colon, so an IPv6 address
    // travels under a name that `resolve` turns back.
    let server = if let Ok(ip) = address.parse::<std::net::Ipv6Addr>() {
        let zone = zone.map_or_else(String::new, |zone| {
            let bytes = zone.bytes().map(|b| format!("{b:02x}"));
            format!("z{}", bytes.collect::<String>())
        });
        format!("{:032x}{zone}{IPV6_NAME}", u128::from(ip))
    } else if name.is_empty() && cfg!(target_os = "macos") {
        // macOS resolves an empty host to this machine.
        "localhost".to_owned()
    } else if name.is_empty() || name.contains([':', '[', '/']) {
        return Err(ProxyProblem::Unreachable);
    } else {
        name.to_owned()
    };
    // `urllib` sends credentials only with a user and a password.
    let login = match credentials.and_then(|text| text.split_once(':')) {
        Some((user, password)) if !user.is_empty() && !password.is_empty() => {
            format!("{}:{}@", unquoted(user), unquoted(password))
        }
        _ => String::new(),
    };
    Ok(format!("http://{login}{server}:{port}"))
}

/// The digits `int` reads in `text`: spaces around them, a plus sign and one
/// `_` between two digits are allowed. Anything else comes back unchanged.
fn python_int(text: &str) -> String {
    let trimmed = text.trim();
    let digits = trimmed.strip_prefix('+').unwrap_or(trimmed);
    let groups = digits.split('_').collect::<Vec<_>>();
    let whole = groups
        .iter()
        .all(|group| !group.is_empty() && group.bytes().all(|b| b.is_ascii_digit()));
    if whole {
        groups.concat()
    } else {
        text.to_owned()
    }
}

const IPV6_NAME: &str = ".ipv6.invalid";

/// The addresses of a `host:port` that `ureq` is about to dial.
pub(crate) fn resolve(netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::net::ToSocketAddrs;
    if let Some((name, port)) = netloc.split_once(IPV6_NAME) {
        let bad = || std::io::Error::other("an address this client did not write");
        let (hex, zone) = name.split_once('z').unwrap_or((name, ""));
        let ip = std::net::Ipv6Addr::from(u128::from_str_radix(hex, 16).map_err(|_| bad())?);
        let port: u16 = port
            .strip_prefix(':')
            .and_then(|p| p.parse().ok())
            .ok_or_else(bad)?;
        if zone.is_empty() {
            return Ok(vec![(ip, port).into()]);
        }
        let zone = (0..zone.len())
            .step_by(2)
            .map(|at| {
                zone.get(at..at + 2)
                    .and_then(|b| u8::from_str_radix(b, 16).ok())
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(bad)?;
        let host = format!("{ip}%{}", String::from_utf8_lossy(&zone));
        return Ok((host.as_str(), port).to_socket_addrs()?.collect());
    }
    Ok(netloc.to_socket_addrs()?.collect())
}

/// `urllib.parse.unquote`: bytes that are not UTF-8 become U+FFFD.
pub fn unquoted(text: &str) -> String {
    let mut parts = text.split('%');
    let mut out = parts.next().unwrap_or("").as_bytes().to_vec();
    for part in parts {
        match part
            .get(..2)
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            Some(hex) => {
                out.extend(u8::from_str_radix(hex, 16));
                out.extend_from_slice(&part.as_bytes()[2..]);
            }
            None => {
                out.push(b'%');
                out.extend_from_slice(part.as_bytes());
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What names a proxy for this host: a variable's name (never its value), or
/// the system settings. This client uses no proxy, so such a request is
/// refused and never goes around it.
fn proxy_source(
    env: &dyn Fn(&str) -> Option<String>,
    system: &dyn Fn() -> bool,
    host: &str,
) -> Option<&'static str> {
    if bypassed(env, host) {
        return None;
    }
    PROXY_VARS
        .iter()
        .find(|name| env(name).is_some_and(|value| !value.is_empty()))
        .copied()
        .or_else(|| system().then_some("the system proxy settings"))
}

/// True when a command leaves the request to Python: a proxy applies, or the
/// system settings name one and no variable does. `NO_PROXY` alone does not
/// decide that last case here.
fn hands_over(env: &dyn Fn(&str) -> Option<String>, system: &dyn Fn() -> bool, host: &str) -> bool {
    proxy_source(env, system, host).is_some()
        || (PROXY_VARS
            .iter()
            .all(|name| env(name).is_none_or(|value| value.is_empty()))
            && system())
}

fn read_proxy_with_retry(
    mut read: impl FnMut() -> std::result::Result<String, ()>,
) -> std::result::Result<String, ()> {
    read().or_else(|()| read())
}

/// What `scutil --proxy` prints: empty off macOS, an error when it gives no
/// answer. Cache the outcome for the process.
fn system_settings() -> std::result::Result<String, ()> {
    static SETTINGS: OnceLock<std::result::Result<String, ()>> = OnceLock::new();
    SETTINGS
        .get_or_init(|| {
            if !cfg!(target_os = "macos") {
                return Ok(String::new());
            }
            read_proxy_with_retry(|| {
                let mut command = Command::new("/usr/sbin/scutil");
                command.arg("--proxy");
                match run(command, None, SCUTIL_LIMIT) {
                    Ok((true, text)) => Ok(text),
                    _ => Err(()),
                }
            })
        })
        .clone()
}

/// True when the macOS system settings turn on a proxy, or `scutil` cannot
/// say.
fn system_proxy() -> bool {
    system_settings().map_or(true, |text| {
        text.lines()
            .any(|line| matches!(line.trim(), "HTTPEnable : 1" | "HTTPSEnable : 1"))
    })
}

/// Why a tool gave no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// It could not be started.
    Start,
    /// It started and did not finish in time; it is then stopped.
    Unfinished,
}

/// Run a tool and give it `limit`: (success, stdout).
fn run(
    command: Command,
    input: Option<&str>,
    limit: Duration,
) -> std::result::Result<(bool, String), NoAnswer> {
    let (status, stdout, _) = run_with_status(command, input, limit, false)?;
    Ok((status.success(), stdout))
}

/// Preserve the exit status for callers with tool-specific retry rules. Discard stderr.
pub fn read_tool_status(
    command: Command,
    limit: Duration,
) -> std::result::Result<(std::process::ExitStatus, String), NoAnswer> {
    let (status, stdout, _) = run_with_status(command, None, limit, false)?;
    Ok((status, stdout))
}

/// Some tools use a nonzero exit for a normal empty answer. Return the
/// status only when no diagnostic was written. Never retain diagnostic text.
pub fn quiet_tool(command: Command, limit: Duration) -> Option<(std::process::ExitStatus, String)> {
    let (status, stdout, quiet) = run_with_status(command, None, limit, true).ok()?;
    quiet.then_some((status, stdout))
}

/// Like quiet_tool, with a dedicated process group for counters that spawn helpers.
pub fn quiet_group(
    command: Command,
    limit: Duration,
) -> Option<(std::process::ExitStatus, String)> {
    let (status, stdout, quiet) = run_command(command, None, limit, true, true).ok()?;
    quiet.then_some((status, stdout))
}

fn run_with_status(
    command: Command,
    input: Option<&str>,
    limit: Duration,
    check_stderr: bool,
) -> std::result::Result<(std::process::ExitStatus, String, bool), NoAnswer> {
    run_command(command, input, limit, check_stderr, false)
}

fn run_command(
    mut command: Command,
    input: Option<&str>,
    limit: Duration,
    check_stderr: bool,
    group: bool,
) -> std::result::Result<(std::process::ExitStatus, String, bool), NoAnswer> {
    #[cfg(unix)]
    if group {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(if check_stderr {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = command.spawn().map_err(|_| NoAnswer::Start)?;
    #[cfg(unix)]
    let pid = child.id() as libc::pid_t;
    let unfinished = || {
        #[cfg(unix)]
        if group && pid > 1 {
            // SAFETY: this child started its own group, separate from the caller.
            unsafe { libc::killpg(pid, libc::SIGKILL) };
        }
        NoAnswer::Unfinished
    };
    // Drain both pipes concurrently. A descendant can keep either one open.
    let diagnostic = child.stderr.take().map(|mut stderr| {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let quiet = matches!(std::io::copy(&mut stderr, &mut std::io::sink()), Ok(0));
            let _ = send.send(quiet);
        });
        receive
    });
    if let Some(text) = input {
        child
            .stdin
            .take()
            .ok_or(NoAnswer::Unfinished)?
            .write_all(text.as_bytes())
            .map_err(|_| NoAnswer::Unfinished)?;
    }
    let mut stdout = child.stdout.take().ok_or(NoAnswer::Unfinished)?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let result = stdout.read_to_end(&mut text).map(|_| text);
        let _ = send.send(result);
    });
    let end = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let error = unfinished();
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
    };
    let remaining = || end.saturating_duration_since(Instant::now());
    let text = receive
        .recv_timeout(remaining())
        .map_err(|_| unfinished())?
        .map_err(|_| NoAnswer::Unfinished)?;
    let quiet = diagnostic
        .map(|rx| rx.recv_timeout(remaining()))
        .transpose()
        .map_err(|_| unfinished())?
        .unwrap_or(true);
    Ok((status, String::from_utf8_lossy(&text).into_owned(), quiet))
}

/// A local tool's stdout, whatever its exit status. The limit also covers a
/// child of the tool that keeps the pipe open after the tool ends.
pub fn tool_output(command: Command, limit: Duration) -> Option<String> {
    Some(run(command, None, limit).ok()?.1)
}

/// Read a local tool's output under the caller's deadline.
pub fn read_tool(command: Command, limit: Duration) -> Option<String> {
    match run(command, None, limit).ok()? {
        (true, output) => Some(output),
        _ => None,
    }
}

/// Give a local reader a request on stdin under the caller's deadline.
pub fn read_tool_input(command: Command, input: &str, limit: Duration) -> Option<String> {
    let (ok, output) = run(command, Some(input), limit).ok()?;
    ok.then_some(output)
}

/// Read a local repository without inheriting a Git hook's repository state.
pub fn git_read(path: &std::path::Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command.arg("-C").arg(path).args(args);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    command.env("GIT_OPTIONAL_LOCKS", "0");
    match run(command, None, Duration::from_secs(30)).ok()? {
        (true, output) => Some(
            output
                .trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
                .to_owned(),
        ),
        _ => Some(String::new()),
    }
}

/// The absolute target of a `Location` header; None for a form this client
/// does not follow.
fn target(source: &str, location: &str) -> Option<String> {
    // Absolute only with a scheme of its own: a query may hold a URL.
    if ::url::Url::parse(location).is_ok() {
        return Some(location.to_owned());
    }
    // A relative path or `//host/path` is joined, as `urllib` does.
    if !location.starts_with('/') || location.starts_with("//") {
        let joined = ::url::Url::parse(source).ok()?.join(location).ok()?;
        return Some(joined.into());
    }
    let (scheme, rest) = source.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    Some(format!("{scheme}://{authority}{location}"))
}

#[derive(Clone, Copy)]
struct PublicPage {
    max_bytes: usize,
    resolve: fn(&http::Url) -> Result<Vec<SocketAddr>>,
}

/// The type of `URLError.reason` that `urllib` gives for the same failure.
fn urllib_reason(error: &ureq::Transport) -> &'static str {
    if error.kind() == ureq::ErrorKind::Dns {
        return "gaierror";
    }
    if error.to_string().contains("invalid peer certificate") {
        return "SSLCertVerificationError";
    }
    let mut cause = std::error::Error::source(error);
    while let Some(inner) = cause {
        match inner
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind)
        {
            Some(std::io::ErrorKind::ConnectionRefused) => return "ConnectionRefusedError",
            Some(std::io::ErrorKind::ConnectionReset) => return "ConnectionResetError",
            _ => cause = inner.source(),
        }
    }
    "OSError"
}

/// What bounds a request: the whole read by time and size, or each step of
/// it by time, as `urllib` does.
#[derive(Clone, Copy, PartialEq)]
enum Limits {
    Whole,
    EachStep,
}

/// True when a read or write gave no byte in its time.
fn stalled(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{TimedOut, WouldBlock};
    matches!(error.kind(), TimedOut | WouldBlock)
}

/// One request and its redirects under the `Whole` limits.
#[allow(clippy::too_many_arguments)]
fn request(
    url: &str,
    headers: &[(&str, String)],
    body: Option<&str>,
    deadline: Option<Instant>,
    allowed: Option<&[String]>,
    public: Option<PublicPage>,
    no_redirect: bool,
    plain_http: bool,
    rule: ProxyRule,
    keep_partial: bool,
) -> Result<(u16, String, Vec<u8>)> {
    exchange(
        url,
        headers,
        body,
        deadline,
        allowed,
        public,
        no_redirect,
        plain_http,
        rule,
        keep_partial,
        Limits::Whole,
    )
}

/// One request and its redirects: (status, reason, body). A POST is not
/// redirected.
#[allow(clippy::too_many_arguments)]
fn exchange(
    url: &str,
    headers: &[(&str, String)],
    body: Option<&str>,
    deadline: Option<Instant>,
    allowed: Option<&[String]>,
    public: Option<PublicPage>,
    no_redirect: bool,
    plain_http: bool,
    rule: ProxyRule,
    keep_partial: bool,
    limits: Limits,
) -> Result<(u16, String, Vec<u8>)> {
    http::check_host(url, allowed)?;
    let mut url = url.to_owned();
    let names = headers
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect::<Vec<_>>();
    // How often `urllib` was sent to each address.
    let mut visited = std::collections::BTreeMap::<String, u32>::new();
    let mut redirects_left = http::MAX_REDIRECTS;
    loop {
        let parsed = http::parse_url(&url)?;
        let host = &parsed.host;
        let authority = url
            .split(['/', '?', '#'])
            .nth(2)
            .unwrap_or(host)
            .to_ascii_lowercase();
        let proxy = if public.is_some() {
            None
        } else {
            rule(&parsed.scheme, &authority).map_err(|()| {
                SourceError::connector("the configured proxy needs the Python transport")
            })?
        };
        if public.is_none()
            && !plain_http
            && parsed.scheme != "https"
            && !matches!(http::policy_host(host), "127.0.0.1" | "localhost" | "::1")
        {
            return Err(SourceError::connector(format!(
                "plain HTTP is refused, so {} was not read (fix: use an https address)",
                http::policy_host(host)
            )));
        }
        // Read the trust roots before the time left is counted.
        let tunnel = if proxy.is_some() && parsed.scheme == "https" {
            let tls = proxy_send::TunnelTls::shared();
            Some(tls.map_err(|error| SourceError::new("URLError", error.to_string()))?)
        } else {
            None
        };
        let mut limit = Duration::from_secs(http::TIMEOUT_SECONDS);
        if let Some(end) = deadline {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(timed_out());
            }
            limit = limit.min(left);
        }
        let builder = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0);
        // An overall timeout would replace the limits of each step.
        let mut builder = match limits {
            Limits::Whole => builder.timeout(limit),
            Limits::EachStep => builder
                .timeout_connect(limit)
                .timeout_read(limit)
                .timeout_write(limit),
        };
        if let Some(page) = public {
            let addresses = (page.resolve)(&parsed)?;
            builder = builder.resolver(move |_: &str| Ok(addresses.clone()));
        } else {
            builder = builder.resolver(resolve);
        }
        if let Some(proxy) = proxy {
            builder = builder.proxy(proxy);
        }
        if let Some(tls) = tunnel {
            builder = builder.tls_connector(tls);
        }
        let agent = builder.build();
        let mut call = agent.request(if body.is_some() { "POST" } else { "GET" }, &url);
        call = call.set("User-Agent", "careerbrew");
        for (name, value) in headers {
            call = call.set(name, value);
        }
        let response = match match body {
            Some(form) => call.send_string(form),
            None => call.call(),
        } {
            Ok(response) | Err(ureq::Error::Status(_, response)) => response,
            Err(ureq::Error::Transport(error)) => {
                if deadline.is_some_and(|end| Instant::now() >= end) {
                    return Err(timed_out());
                }
                // `urllib` raises TimeoutError for an answer that does not
                // come, and URLError for a host it cannot connect to.
                if limits == Limits::EachStep
                    && error.kind() == ureq::ErrorKind::Io
                    && std::error::Error::source(&error)
                        .and_then(|cause| cause.downcast_ref::<std::io::Error>())
                        .is_some_and(stalled)
                {
                    return Err(timed_out());
                }
                if public.is_some() && error.kind() == ureq::ErrorKind::BadStatus {
                    return Err(SourceError::new(
                        "BadStatusLine",
                        "malformed HTTP status line",
                    ));
                }
                // A stream caller prints the cause by the name `urllib` gives it.
                let why = if keep_partial {
                    urllib_reason(&error).to_owned()
                } else {
                    format!("{host} could not be reached ({})", error.kind())
                };
                return Err(SourceError::new("URLError", why));
            }
        };
        let code = response.status();
        let reason = response.status_text().trim().to_owned();
        // `urllib` follows only these codes of a link.
        let follows = match limits {
            Limits::Whole => (300..400).contains(&code) && body.is_none() && !no_redirect,
            Limits::EachStep => matches!(code, 301..=303 | 307 | 308),
        };
        if follows {
            if let Some(next) = response.header("location").and_then(|location| {
                // A calendar link follows a relative target, as `urllib` does.
                if public.is_some() || plain_http {
                    return ::url::Url::parse(&url)
                        .ok()?
                        .join(location)
                        .ok()
                        .map(Into::into);
                }
                target(&url, location)
            }) {
                url = http::redirect(&url, &next, &names, allowed)
                    .map_err(|error| error.with_status(code))?;
                if redirects_left == 0 {
                    return Err(SourceError::connector("too many redirects").with_status(code));
                }
                redirects_left -= 1;
                if limits == Limits::EachStep {
                    let times = visited.entry(url.clone()).or_default();
                    if *times >= 4 {
                        return Err(SourceError::connector("too many redirects").with_status(code));
                    }
                    *times += 1;
                    // `urllib` reads the body before it goes on.
                    std::io::copy(&mut response.into_reader(), &mut std::io::sink()).map_err(
                        |error| {
                            match stalled(&error) {
                                true => timed_out(),
                                false => SourceError::new("OSError", "redirect answer was cut off"),
                            }
                            .with_status(code)
                        },
                    )?;
                }
                continue;
            }
        }
        // Keep POST data at the first endpoint. Report a denied destination
        // before returning the redirect status to the caller.
        if body.is_some() && matches!(code, 301..=303) {
            if let Some(next) = response
                .header("location")
                .and_then(|location| target(&url, location))
            {
                http::redirect(&url, &next, &names, allowed)
                    .map_err(|error| error.with_status(code))?;
            }
        }
        // An incomplete error body must not hide a received status.
        // Only the sign-in form consumes an HTTP error response as JSON.
        let form_error = matches!(code, 400 | 401)
            && headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("Content-Type")
                    && value == "application/x-www-form-urlencoded"
            });
        if !(200..300).contains(&code) && !form_error {
            if code == 429 && body.is_some() {
                let mut error = status_error(code, &reason);
                error.retry_after_seconds = response
                    .header("Retry-After")
                    .and_then(|value| value.trim().parse().ok());
                return Err(error);
            }
            return Ok((code, reason, Vec::new()));
        }
        let mut data = Vec::new();
        let most = match limits {
            Limits::Whole => http::MAX_RESPONSE_BYTES,
            // `urllib` reads any size.
            Limits::EachStep => u64::MAX - 1,
        };
        response
            .into_reader()
            .take(public.map_or(most + 1, |page| page.max_bytes as u64))
            .read_to_end(&mut data)
            .or_else(|error| {
                let late = limits == Limits::EachStep && stalled(&error);
                if late || deadline.is_some_and(|end| Instant::now() >= end) {
                    Err(timed_out())
                } else if keep_partial && !data.is_empty() {
                    Ok(data.len())
                } else {
                    Err(SourceError::new(
                        "OSError",
                        format!("{host} answer was cut off"),
                    ))
                }
            })?;
        if data.len() as u64 > most {
            return Err(SourceError::new("OSError", "response exceeds its bound"));
        }
        return Ok((code, reason, data));
    }
}

/// `secrets._check_policy`: call it before every secret read.
pub fn check_backend(kind: &str) -> Result<()> {
    let policy = careerbrew_setup::plugins::effective_policy()?;
    let Some(allowed) = crate::field(&policy, "secret_backends").filter(|value| !value.is_null())
    else {
        return Ok(());
    };
    if allowed
        .as_array()
        .is_some_and(|list| list.iter().any(|item| item.as_str() == Some(kind)))
    {
        return Ok(());
    }
    let allowed = careerbrew_setup::cli::python_repr(allowed);
    Err(SourceError::new(
        "SecretError",
        format!("secret backend {kind} is not allowed by plugin policy (allowed: {allowed})"),
    ))
}

fn user() -> Result<String> {
    user_within(SECRET_TOOL_LIMIT)
}

fn user_within(limit: Duration) -> Result<String> {
    ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        // `getpass.getuser` then asks the user database.
        .or_else(|| {
            let mut command = Command::new("/usr/bin/id");
            command.arg("-un");
            match run(command, None, limit) {
                Ok((true, text)) if !text.trim().is_empty() => Some(text.trim().to_owned()),
                _ => None,
            }
        })
        .ok_or_else(|| SourceError::new("SecretError", "cannot name the current user"))
}

/// A secret tool's answer, empty when it has none. A tool that cannot start
/// (`OSError`) or does not answer in time (`TimeoutError`) is not a missing
/// secret.
fn tool_within(name: &str, args: &[&str], limit: Duration) -> Result<String> {
    let mut command = Command::new(name);
    command.args(args);
    match run(command, None, limit) {
        Ok((true, text)) => Ok(text.trim().to_owned()),
        Ok(_) => Ok(String::new()),
        Err(NoAnswer::Start) => Err(SourceError::new(
            "OSError",
            format!("{name} could not be run"),
        )),
        Err(NoAnswer::Unfinished) => Err(SourceError::new(
            "TimeoutError",
            format!("{name} did not answer in time"),
        )),
    }
}

/// `secrets.resolve`: an `env:`, `keychain:` or `op://` reference. The value
/// reaches a request header only, never an error or a report.
pub fn secret(reference: &str) -> Result<String> {
    secret_within(reference, SECRET_TOOL_LIMIT)
}

/// `secret`, whose tool also ends within `left`.
pub fn secret_within(reference: &str, left: Duration) -> Result<String> {
    secret_bounded(reference, left.min(SECRET_TOOL_LIMIT))
}

/// `secret` that waits for a slow approval as Python does, which sets no
/// limit. One day stands for no limit.
pub fn secret_waiting(reference: &str) -> Result<String> {
    secret_bounded(reference, Duration::from_secs(24 * 60 * 60))
}

fn secret_bounded(reference: &str, limit: Duration) -> Result<String> {
    let start = Instant::now();
    let left = || limit.checked_sub(start.elapsed()).ok_or_else(timed_out);
    let kind = careerbrew_vault::secrets::backend_of(reference)?;
    check_backend(kind)?;
    let value = match kind {
        "env" => std::env::var(&reference[4..]).unwrap_or_default(),
        "keychain" => tool_within(
            "security",
            &[
                "find-generic-password",
                "-s",
                &reference[9..],
                "-a",
                &user_within(left()?.min(SECRET_TOOL_LIMIT))?,
                "-w",
            ],
            left()?,
        )?,
        _ => tool_within("op", &["read", reference], limit)?,
    };
    if value.is_empty() {
        return Err(SourceError::new(
            "MissingSecretError",
            format!(
                "secret {kind} reference did not resolve (fix: `careerbrew connect <name>` or check the reference)"
            ),
        ));
    }
    Ok(value)
}

fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Save a token in the Keychain. `security -i` reads the command from stdin,
/// so the token never appears in an argument list.
pub fn store_keychain(service: &str, value: &str) -> Result<()> {
    check_backend("keychain")?;
    let user = user()?;
    // The interactive security process accepts one command per line.
    if [service, &user, value]
        .iter()
        .any(|text| text.contains(['\n', '\r', '\0']))
    {
        return Err(SourceError::new(
            "SecretError",
            "Keychain input must fit on one line",
        ));
    }
    let line = [
        "add-generic-password",
        "-U",
        "-s",
        service,
        "-a",
        &user,
        "-w",
        value,
    ]
    .map(shell_quote)
    .join(" ");
    let mut command = Command::new("security");
    command.arg("-i");
    if !matches!(
        run(command, Some(&format!("{line}\n")), SECRET_TOOL_LIMIT),
        Ok((true, _))
    ) {
        return Err(SourceError::new(
            "SecretError",
            "could not write to the Keychain (fix: unlock the login keychain)",
        ));
    }
    Ok(())
}

/// One Keychain item of this user. `None` only when the Keychain answers that
/// it has no such item (`security` exit 44); a locked Keychain is an error.
pub fn keychain_item(service: &str) -> Result<Option<String>> {
    check_backend("keychain")?;
    let user = user()?;
    let mut command = Command::new("security");
    command.args(["find-generic-password", "-s", service, "-a", &user, "-w"]);
    match run_with_status(command, None, SECRET_TOOL_LIMIT, false) {
        Ok((status, text, _)) if status.success() && !text.trim().is_empty() => {
            Ok(Some(text.trim().to_owned()))
        }
        Ok((status, ..)) if status.code() == Some(44) => Ok(None),
        _ => Err(SourceError::new(
            "SecretError",
            "the Keychain cannot be read (fix: unlock the login keychain)",
        )),
    }
}

/// Remove one Keychain item of this user. A missing item is no error.
pub fn delete_keychain(service: &str) -> Result<()> {
    check_backend("keychain")?;
    let user = user()?;
    let args = ["delete-generic-password", "-s", service, "-a", &user];
    tool_within("security", &args, SECRET_TOOL_LIMIT).map(drop)
}

/// The browser prompt and private polling code from Microsoft's device flow.
pub struct OutlookDevice {
    pub verification_uri: String,
    pub user_code: String,
    pub expires: Duration,
    interval: Duration,
    device_code: String,
}

pub fn outlook_device_start(
    transport: &Transport,
    client: &str,
    tenant: &str,
    allowed: Option<&[String]>,
) -> Result<OutlookDevice> {
    let flow = transport.within(Duration::from_secs(30)).post_form(
        &outlook_form_url(tenant, "devicecode"),
        &[("client_id", client), ("scope", SCOPES)],
        allowed,
    )?;
    let read = |key| flow[key].as_str().filter(|value| !value.is_empty());
    let missing = || {
        SourceError::connector(format!(
        "outlook: Microsoft gave no device code ({}) (fix: check outlook_client_id and outlook_tenant; the app registration must allow public client flows)",
        read("error").unwrap_or("no answer"),
    ))
    };
    let seconds = |key, default| {
        let value = flow[key]
            .as_f64()
            .filter(|value| *value != 0.0)
            .unwrap_or(default);
        Duration::try_from_secs_f64(value)
            .ok()
            .filter(|duration| *duration <= Duration::from_secs(3600))
            .ok_or_else(|| {
                SourceError::connector("outlook: Microsoft returned invalid device code timing")
            })
    };
    Ok(OutlookDevice {
        device_code: read("device_code").ok_or_else(missing)?.to_owned(),
        user_code: read("user_code").ok_or_else(missing)?.to_owned(),
        verification_uri: read("verification_uri")
            .unwrap_or("https://microsoft.com/devicelogin")
            .to_owned(),
        expires: seconds("expires_in", 900.0)?,
        interval: seconds("interval", 5.0)?,
    })
}

pub struct OutlookTokens {
    pub access: String,
    pub refresh: String,
}

pub fn outlook_device_poll(
    transport: &Transport,
    client: &str,
    tenant: &str,
    flow: OutlookDevice,
    allowed: Option<&[String]>,
) -> Result<OutlookTokens> {
    let url = outlook_form_url(tenant, "token");
    poll_token(transport, &url, client, flow, allowed, std::thread::sleep)
}

/// Python's `OSError`: what `urllib` raises for the network and for a status.
fn is_os_error(class: &str) -> bool {
    matches!(
        class,
        "URLError" | "HTTPError" | "TimeoutError" | "OSError" | "FileNotFoundError"
    )
}

/// A refresh that got no answer: the sign-in may still be fine.
fn sign_in_unreachable(error: SourceError) -> SourceError {
    if !is_os_error(error.class) {
        return error;
    }
    SourceError::connector(format!(
        "outlook: could not reach Microsoft sign-in ({}) (fix: check the network, then try again)",
        error.class
    ))
}

fn poll_token(
    transport: &Transport,
    url: &str,
    client: &str,
    flow: OutlookDevice,
    allowed: Option<&[String]>,
    mut sleep: impl FnMut(Duration),
) -> Result<OutlookTokens> {
    let deadline = Instant::now() + flow.expires;
    let mut interval = flow.interval;
    let fields = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("client_id", client),
        ("device_code", flow.device_code.as_str()),
    ];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let answer = transport
            .within(remaining.min(Duration::from_secs(30)))
            .post_form(url, &fields, allowed);
        match answer {
            Ok(answer) => match careerbrew_setup::oauth::classify_poll(&answer).as_str() {
                "done" => {
                    let access = answer["access_token"].as_str().ok_or_else(|| {
                        SourceError::connector(
                            "outlook: Microsoft answered with an invalid access token",
                        )
                    })?;
                    let refresh = answer["refresh_token"].as_str().ok_or_else(|| {
                        SourceError::connector(
                            "outlook: Microsoft answered with an invalid refresh token",
                        )
                    })?;
                    return Ok(OutlookTokens {
                        access: access.to_owned(),
                        refresh: refresh.to_owned(),
                    });
                }
                "slow" => interval += Duration::from_secs(5),
                "wait" => {}
                message => return Err(SourceError::connector(message)),
            },
            Err(error) if is_os_error(error.class) => {}
            Err(error) => return Err(error),
        }
        if Instant::now() + interval > deadline {
            return Err(SourceError::connector("outlook: sign-in did not finish: the code expired (fix: run `careerbrew connect outlook` again)"));
        }
        sleep(interval);
    }
}

#[cfg(test)]
static TEST_LOGIN: OnceLock<SocketAddr> = OnceLock::new();

fn outlook_form_url(tenant: &str, leaf: &str) -> String {
    #[cfg(test)]
    if let Some(addr) = TEST_LOGIN.get() {
        assert!(addr.ip().is_loopback());
        return format!("http://{addr}/{leaf}");
    }
    format!(
        "{LOGIN}/{}/oauth2/v2.0/{leaf}",
        form_encode(tenant).replace('+', "%20")
    )
}

/// Access tokens by refresh-token reference, for one process.
fn access_tokens() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static TOKENS: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    TOKENS.get_or_init(Mutex::default)
}

fn reconnect(message: &str) -> SourceError {
    SourceError::new(
        "ReconnectNeeded",
        format!("{message} (Reconnect Outlook: run `careerbrew connect outlook` in your terminal)"),
    )
}

/// `msauth.bearer`: a fresh access token for a device sign-in, else the stored
/// token itself.
pub fn outlook_bearer(
    transport: &Transport,
    cfg: &Value,
    allowed: Option<&[String]>,
) -> Result<String> {
    outlook_bearer_in_read(transport, cfg, allowed, false)
}

/// A successful refresh may clear the shared marker only if this read
/// has not already found another sign-in that needs the owner's help.
pub fn outlook_bearer_in_read(
    transport: &Transport,
    cfg: &Value,
    allowed: Option<&[String]>,
    prior_failure: bool,
) -> Result<String> {
    let reference = crate::text(crate::field(cfg, "token"));
    if crate::text(crate::field(cfg, "auth")) != "device" {
        return secret(&reference);
    }
    kept_for_process(
        transport,
        &reference,
        || refreshed(transport, cfg, &reference, allowed),
        || {
            if !prior_failure {
                careerbrew_setup::oauth::write_reconnect(false)?;
            }
            Ok(())
        },
    )
}

/// `msauth._ACCESS`: one refresh per process and sign-in. `refresh` gives the
/// access token and its life in seconds. `kept` runs after a new token is
/// stored, so its failure costs no second refresh.
pub fn kept_for_process(
    transport: &Transport,
    reference: &str,
    refresh: impl FnOnce() -> Result<(String, f64)>,
    kept: impl FnOnce() -> Result<()>,
) -> Result<String> {
    // Recorded answers are one test's own: no token outlives them.
    let cache = matches!(transport, Transport::Network { .. });
    if cache {
        if let Ok(tokens) = access_tokens().lock() {
            if let Some((token, until)) = tokens.get(reference) {
                if Instant::now() < *until {
                    return Ok(token.clone());
                }
            }
        }
    }
    let (token, seconds) = refresh()?;
    if cache {
        let until = Instant::now()
            + Duration::from_secs_f64((seconds - EARLY_SECONDS).clamp(0.0, 86_400.0));
        if let Ok(mut tokens) = access_tokens().lock() {
            tokens.insert(reference.to_owned(), (token.clone(), until));
        }
    }
    kept()?;
    Ok(token)
}

/// The refresh request itself, and what it stores.
fn refreshed(
    transport: &Transport,
    cfg: &Value,
    reference: &str,
    allowed: Option<&[String]>,
) -> Result<(String, f64)> {
    let client = crate::text(crate::field(cfg, "client_id"));
    if client.is_empty() {
        careerbrew_setup::oauth::write_reconnect(true)?;
        return Err(reconnect("outlook: the connector has no client ID"));
    }
    let mut tenant = crate::text(crate::field(cfg, "tenant"));
    if tenant.is_empty() {
        tenant = careerbrew_setup::oauth::DEFAULT_TENANT.to_owned();
    }
    let url = outlook_form_url(&tenant, "token");
    let refresh = secret(reference)?;
    refresh_grant(transport, &url, &client, &refresh, allowed, |new| {
        if let Some(service) = reference.strip_prefix("keychain:") {
            // A locked Keychain can keep the old token; this read goes on.
            let _ = store_keychain(service, new);
        }
    })
}

fn refresh_grant(
    transport: &Transport,
    url: &str,
    client: &str,
    refresh: &str,
    allowed: Option<&[String]>,
    store_rotated: impl FnOnce(&str),
) -> Result<(String, f64)> {
    let answer = transport
        .post_form(
            url,
            &[
                ("grant_type", "refresh_token"),
                ("client_id", client),
                ("refresh_token", refresh),
                ("scope", SCOPES),
            ],
            allowed,
        )
        .map_err(sign_in_unreachable)?;
    let verdict = careerbrew_setup::oauth::classify_refresh(&answer);
    if verdict == "reconnect" {
        careerbrew_setup::oauth::write_reconnect(true)?;
        return Err(reconnect("outlook: the sign-in expired"));
    }
    if verdict != "token" {
        return Err(SourceError::connector(verdict));
    }
    let token = crate::text(crate::field(&answer, "access_token"));
    let new = crate::text(crate::field(&answer, "refresh_token"));
    if !new.is_empty() {
        store_rotated(&new);
    }
    let seconds = crate::field(&answer, "expires_in")
        .and_then(Value::as_f64)
        .unwrap_or(3600.0);
    Ok((token, seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_redirect_target_is_joined_to_the_source() {
        let from = "https://a.example/x/y";
        for (location, to) in [
            ("page", "https://a.example/x/page"),
            ("//b.example/z", "https://b.example/z"),
            ("/z", "https://a.example/z"),
            (
                "/x/final?next=https://c.example/a",
                "https://a.example/x/final?next=https://c.example/a",
            ),
            (
                "final?next=https://c.example/a",
                "https://a.example/x/final?next=https://c.example/a",
            ),
            ("https://d.example/q", "https://d.example/q"),
        ] {
            assert_eq!(target(from, location).as_deref(), Some(to), "{location}");
        }
    }
    use std::io::ErrorKind;
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::Instant;

    /// How long a test server waits for a client before the test fails.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// The next connection within `wait`, with a time limit on its reads and
    /// writes.
    fn accept_within(listener: &TcpListener, wait: Duration) -> Option<TcpStream> {
        listener.set_nonblocking(true).unwrap();
        let end = Instant::now() + wait;
        while Instant::now() < end {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(PATIENCE)).unwrap();
                    stream.set_write_timeout(Some(PATIENCE)).unwrap();
                    return Some(stream);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("accept: {error}"),
            }
        }
        None
    }

    fn accept(listener: &TcpListener) -> TcpStream {
        accept_within(listener, PATIENCE).expect("no client connected")
    }

    /// Reads the whole request and returns its head in lower case. A server
    /// that closes with unread bytes can reset the connection, and then the
    /// client does not see the answer.
    fn request(stream: &mut TcpStream) -> String {
        request_parts(stream).0
    }

    fn request_parts(stream: &mut TcpStream) -> (String, Vec<u8>) {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap().to_ascii_lowercase();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .map_or(0, |value| value.trim().parse().unwrap());
        let mut body = vec![0; length];
        stream.read_exact(&mut body).unwrap();
        (head, body)
    }

    /// A loopback server that gives one answer per connection and returns
    /// each request head.
    fn serve(answers: Vec<String>) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let server = thread::spawn(move || {
            answers
                .into_iter()
                .map(|answer| {
                    let mut stream = accept(&listener);
                    let head = request(&mut stream);
                    stream.write_all(answer.as_bytes()).unwrap();
                    head
                })
                .collect()
        });
        (base, server)
    }

    fn answer(status: &str, extra: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    const NET: Transport = Transport::Network { deadline: None };

    #[test]
    fn all_proxy_alone_is_read_directly_as_urllib_does() {
        for (name, value, only) in [
            ("ALL_PROXY", "socks5://proxy:1", true),
            ("all_proxy", "http://proxy:1", true),
            ("HTTPS_PROXY", "socks5://proxy:1", false),
            ("ALL_PROXY", "", false),
        ] {
            let env = |asked: &str| (asked == name).then(|| value.to_owned());
            assert_eq!(all_proxy_only("https", &env), only, "{name}={value}");
        }
        let both = |asked: &str| {
            matches!(asked, "ALL_PROXY" | "https_proxy").then(|| "http://proxy:1".to_owned())
        };
        assert!(!all_proxy_only("https", &both));
    }

    fn token() -> Vec<(&'static str, String)> {
        vec![("Authorization", "Bearer synthetic".to_owned())]
    }

    fn link_fixture_addresses(parsed: &http::Url) -> Result<Vec<SocketAddr>> {
        if parsed.host != "live-link.example.invalid" {
            return Err(SourceError::connector("fixture target is private"));
        }
        Ok(vec![SocketAddr::from(([127, 0, 0, 1], parsed.port))])
    }

    #[test]
    fn public_page_rechecks_redirect_addresses_and_caps_the_body() {
        let (base, server) = serve(vec![
            answer("302 Found", "Location: summary\r\n", ""),
            answer("200 OK", "", "longer body"),
        ]);
        let url = format!(
            "{}/folder/start",
            base.replace("127.0.0.1", "live-link.example.invalid")
        );
        let page = NET
            .public_page(&url, None, 6, link_fixture_addresses)
            .unwrap();
        assert_eq!(page, b"longer");
        let requests = server.join().unwrap();
        assert!(requests[1].starts_with("get /folder/summary "));

        let (base, server) = serve(vec![answer(
            "302 Found",
            "Location: http://127.0.0.1:9/private\r\n",
            "",
        )]);
        let url = format!(
            "{}/open",
            base.replace("127.0.0.1", "live-link.example.invalid")
        );
        let error = NET
            .public_page(&url, None, 6, link_fixture_addresses)
            .unwrap_err();
        assert_eq!(error.message, "fixture target is private");
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[test]
    fn a_public_page_with_a_malformed_status_names_the_protocol_error() {
        let (base, server) = serve(vec!["invalid status\r\n\r\n".to_owned()]);
        let url = base.replace("127.0.0.1", "live-link.example.invalid");
        let error = NET
            .public_page(&url, None, 100, link_fixture_addresses)
            .unwrap_err();
        assert_eq!(error.class, "BadStatusLine");
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[test]
    fn the_token_is_sent_and_a_same_origin_redirect_is_followed() {
        let (base, server) = serve(vec![
            answer("302 Found", "Location: /next\r\n", ""),
            answer("200 OK", "", "{\"ok\": true}"),
        ]);
        let value = NET
            .get_json(&format!("{base}/first"), &token(), None)
            .unwrap();
        assert_eq!(value["ok"], true);
        let requests = server.join().unwrap();
        assert!(requests[1].starts_with("get /next "));
        assert!(requests[1].contains("authorization: bearer synthetic"));
    }

    #[test]
    fn a_redirect_to_another_address_never_takes_the_token() {
        let (base, server) = serve(vec![answer(
            "302 Found",
            "Location: http://localhost:9/steal\r\n",
            "",
        )]);
        let error = NET.get_json(&base, &token(), None).unwrap_err();
        assert!(error.message.contains("carries a token"), "{error:?}");
        server.join().unwrap();
    }

    #[test]
    fn a_status_is_named_and_a_host_outside_the_policy_is_not_read() {
        let (base, server) = serve(vec![answer("401 Unauthorized", "", "{}")]);
        let error = NET.get_json(&base, &token(), None).unwrap_err();
        assert_eq!(error.message, "HTTP Error 401: Unauthorized");
        server.join().unwrap();
        let allowed = vec!["example.com".to_owned()];
        let error = NET
            .get_json("https://example.org/", &[], Some(&allowed))
            .unwrap_err();
        assert!(error.message.contains("allowed_hosts"));
    }

    #[test]
    fn the_sign_in_keeps_waiting_through_an_http_error() {
        for (initial, next, waits) in [
            (String::new(), "authorization_pending", [5, 5]),
            (
                answer("503 Service Unavailable", "", ""),
                "authorization_pending",
                [5, 5],
            ),
            (
                answer(
                    "400 Bad Request",
                    "",
                    r#"{"error":"authorization_pending"}"#,
                ),
                "slow_down",
                [5, 10],
            ),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let (sent, seen) = std::sync::mpsc::channel();
            let requests = sent.clone();
            let server = thread::spawn(move || {
                for reply in [
                    initial,
                    answer(
                        "400 Bad Request",
                        "",
                        &serde_json::json!({"error":next}).to_string(),
                    ),
                    answer(
                        "200 OK",
                        "",
                        r#"{"access_token":"synthetic-access","refresh_token":"synthetic-refresh"}"#,
                    ),
                ] {
                    let mut stream = accept(&listener);
                    assert!(request(&mut stream).starts_with("post "));
                    requests.send(None).unwrap();
                    // An empty reply closes the socket without a status line.
                    stream.write_all(reply.as_bytes()).unwrap();
                }
            });
            let flow = OutlookDevice {
                device_code: "synthetic-code".into(),
                user_code: "SYNTH".into(),
                verification_uri: String::new(),
                expires: Duration::from_secs(60),
                interval: Duration::from_secs(5),
            };
            let tokens = poll_token(&NET, &url, "synthetic-client", flow, None, |wait| {
                sent.send(Some(wait)).unwrap();
            })
            .unwrap();
            assert_eq!(tokens.refresh, "synthetic-refresh");
            server.join().unwrap();
            let [first, second] = waits.map(Duration::from_secs);
            assert_eq!(
                seen.try_iter().collect::<Vec<_>>(),
                [None, Some(first), None, Some(second), None]
            );
        }
    }

    #[test]
    fn calendar_then_connector_rotate_the_keychain_once() {
        use serde_json::json;
        use std::{fs, os::unix::fs::PermissionsExt};

        // Only the isolated test process can see the fake security program.
        if std::env::var_os("CB_ROTATION_CHILD").is_none() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let tool = root.join("security");
            fs::write(
                &tool,
                r#"#!/bin/sh
case "$1" in
    find-generic-password)
        [ "$3" = synthetic-calendar ] || exit 1
        echo synthetic-old ;;
    -i)
        read -r line
        echo "$line" >> "$HOME/writes" ;;
    *) exit 1 ;;
esac
"#,
            )
            .unwrap();
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
            let done = Command::new(std::env::current_exe().unwrap())
                .env_clear()
                .env("HOME", root)
                .env("LOGNAME", "synthetic")
                .env("PATH", root)
                .env("CAREERBREW_HOME", root.join("data"))
                .env("CB_ROTATION_CHILD", "1")
                .args([
                    "--exact",
                    "transport::tests::calendar_then_connector_rotate_the_keychain_once",
                ])
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
            assert_eq!(
                fs::read_to_string(root.join("writes")).unwrap(),
                "add-generic-password -U -s synthetic-calendar -a synthetic -w synthetic-rotated\n"
            );
            return;
        }

        let sandbox = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert_eq!(std::env::var_os("PATH").unwrap(), sandbox.as_os_str());
        assert!(sandbox.join("security").is_file());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        TEST_LOGIN.set(addr).unwrap();
        let api = format!("http://{addr}");
        let server = thread::spawn(move || {
            let meeting = |title| {
                json!({"subject": title, "isOrganizer":true,
                "start":{"dateTime":"2026-10-19T09:00:00Z"}, "end":{"dateTime":"2026-10-19T10:00:00Z"}})
            };
            for (index, reply) in [
                json!({"access_token":"synthetic-access", "refresh_token":"synthetic-rotated"}),
                json!({"value":[meeting("Focus time"), meeting("Design review")]}),
                json!({"value":[meeting("Design review")]}),
            ]
            .iter()
            .enumerate()
            {
                let mut stream = accept(&listener);
                let (head, body) = request_parts(&mut stream);
                if index == 0 {
                    assert!(head.starts_with("post /token "));
                    let fields = String::from_utf8(body).unwrap();
                    let fields: Vec<_> = fields.split('&').collect();
                    assert!(fields.contains(&"grant_type=refresh_token"));
                    assert!(fields.contains(&"refresh_token=synthetic-old"));
                } else {
                    assert!(head.starts_with("get /me/calendarview?"));
                    assert!(head.contains("authorization: bearer synthetic-access"));
                    assert!(head.contains(if index == 1 { "$top=100" } else { "$top=500" }));
                }
                stream
                    .write_all(answer("200 OK", "", &reply.to_string()).as_bytes())
                    .unwrap();
            }
        });
        let cfg = json!({"kind":"outlook","auth":"device","token":"keychain:synthetic-calendar","client_id":"synthetic","api":api});
        let mut fetch = |url: &str| {
            let bearer = outlook_bearer(&NET, &cfg, None)?;
            NET.get_json(url, &[("Authorization", format!("Bearer {bearer}"))], None)
        };
        let events = crate::calendar::graph_calendar(
            chrono::NaiveDate::from_ymd_opt(2026, 10, 19).unwrap(),
            crate::calendar::zone("UTC").unwrap(),
            &api,
            &mut fetch,
        )
        .unwrap();
        assert_eq!(
            events.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
            ["Focus time", "Design review"]
        );
        // The component accepts env references only. Both fetches use the same device config.
        std::env::set_var("CB_COMPONENT_TOKEN", "synthetic");
        let mut component = cfg.clone();
        component["token"] = json!("env:CB_COMPONENT_TOKEN");
        let items = crate::connectors::run(&component, "user", &mut fetch, false).unwrap();
        assert_eq!(items[0]["title"], "Organized: Design review");
        server.join().unwrap();
    }

    #[test]
    fn a_form_keeps_an_oauth_error_answer() {
        let (base, server) = serve(vec![answer(
            "400 Bad Request",
            "",
            "{\"error\": \"invalid_grant\"}",
        )]);
        let value = NET.post_form(&base, &[("scope", "a b")], None).unwrap();
        assert_eq!(value["error"], "invalid_grant");
        server.join().unwrap();
        assert_eq!(form_encode("a b/c"), "a+b%2Fc");
    }

    #[test]
    fn a_proxy_page_in_place_of_a_form_answer_is_a_connector_error() {
        let page = "<html>sign in to the proxy</html>";
        let (base, server) = serve(vec![answer("401 Unauthorized", "", page)]);
        let error = NET.post_form(&base, &[], None).unwrap_err();
        assert_eq!(error.class, "ConnectorError");
        assert!(error.message.contains("HTTP 401, not JSON"), "{error:?}");
        assert!(!error.message.contains("sign in to the proxy"), "{error:?}");
        server.join().unwrap();
    }

    #[test]
    fn a_spent_time_limit_stops_before_the_request() {
        let spent = NET.within(Duration::ZERO);
        assert!(spent.expired());
        let error = spent
            .get_json("http://127.0.0.1:9/", &[], None)
            .unwrap_err();
        assert_eq!(error.class, "TimeoutError");
    }

    fn environment<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(have, _)| *have == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    /// Each case is what CPython's `urllib` does with the same variables.
    #[test]
    fn a_page_request_takes_the_proxy_address_urllib_takes() {
        let system = || Ok(String::new());
        let rule = |pairs: &[(&str, &str)]| {
            let env: Vec<(String, String)> = pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            tunnel_rule(&env, &system, "api.example.com:443")
        };
        let to = |address: &str| Ok(Some(format!("http://{address}")));
        for (value, address) in [
            ("socks5://127.0.0.1:9", "127.0.0.1:9"),
            (
                "socks5h://proxy.example.com:1080/",
                "proxy.example.com:1080",
            ),
            ("https://proxy.example.com", "proxy.example.com:443"),
            ("proxy_host:8080", "proxy_host:8080"),
            (
                "http://[::1]:8080",
                "00000000000000000000000000000001.ipv6.invalid:8080",
            ),
            ("http://a%40b:p%3Aq@proxy:1", "a@b:p:q@proxy:1"),
            ("http://lonely@proxy:1", "proxy:1"),
            (
                "http://2001:db8::1:8080",
                "20010db8000000000000000000000001.ipv6.invalid:8080",
            ),
            (
                "http://[fe80::1%25en0]:8080",
                "fe800000000000000000000000000001z656e30.ipv6.invalid:8080",
            ),
            ("[127.0.0.1]:1", "127.0.0.1:1"),
            ("http://[localhost]:8080", "localhost:8080"),
            // `int()` reads spaces, a sign and `_`.
            ("http://127.0.0.1: +0_9 ", "127.0.0.1:9"),
        ] {
            assert_eq!(rule(&[("HTTPS_PROXY", value)]), to(address), "{value}");
        }
        assert_eq!(rule(&[("Https_Proxy", "p:1")]), to("p:1"));
        assert_eq!(
            rule(&[("HTTPS_PROXY", "p:1"), ("https_proxy", "")]),
            Ok(None)
        );
        assert_eq!(rule(&[("ALL_PROXY", "socks5://p:1")]), Ok(None));
        assert_eq!(rule(&[("ftp_proxy", "p:1")]), Ok(None));
        assert_eq!(
            rule(&[("HTTPS_PROXY", "http://proxy:port")]),
            Err(ProxyProblem::Stops("HTTPS_PROXY".to_owned()))
        );
        assert_eq!(
            rule(&[("HTTPS_PROXY", "http:/proxy")]),
            Err(ProxyProblem::NoRequest)
        );
        let skip = ("NO_PROXY", "api.example.com");
        assert_eq!(
            rule(&[("HTTPS_PROXY", "http:/proxy"), skip]),
            Err(ProxyProblem::NoRequest)
        );
        assert_eq!(
            rule(&[("HTTPS_PROXY", "http://proxy:port"), skip]),
            Ok(None)
        );
        assert_eq!(
            resolve("00000000000000000000000000000001.ipv6.invalid:8080").unwrap(),
            ["[::1]:8080".parse().unwrap()]
        );
    }

    #[test]
    fn only_the_proxy_variables_a_page_reads_must_be_utf8() {
        use std::os::unix::ffi::OsStringExt;
        let read = |name: &str| {
            let value = std::ffi::OsString::from_vec(vec![0xff]);
            proxy_variables(std::iter::once((name.into(), value)))
        };
        assert_eq!(
            read("FTP_PROXY"),
            Ok(vec![("FTP_PROXY".to_owned(), "\u{fffd}".to_owned())])
        );
        assert_eq!(read("https_proxy"), Err(ProxyProblem::Unknown));
        assert_eq!(read("NO_PROXY"), Err(ProxyProblem::Unknown));
    }

    /// `_scproxy` needs no port and no tool, and takes any host name.
    #[test]
    fn a_system_proxy_for_a_page_is_read_as_urllib_reads_it() {
        let rule = |settings: std::result::Result<&str, ()>| {
            let system = || settings.map(str::to_owned);
            tunnel_rule(&[], &system, "api.example.com:443")
        };
        let to = |address: &str| Ok(Some(format!("http://{address}")));
        let on = "HTTPSEnable : 1\n";
        for (lines, address) in [
            (
                "HTTPSProxy : proxy_host.example.com\n",
                "proxy_host.example.com:443",
            ),
            (
                "HTTPSProxy : 2001:db8::1\nHTTPSPort : 8080\n",
                "20010db8000000000000000000000001.ipv6.invalid:8080",
            ),
        ] {
            assert_eq!(rule(Ok(&format!("{on}{lines}"))), to(address), "{lines}");
        }
        assert_eq!(rule(Ok("HTTPSEnable : 1\nHTTPSPort : 8080\n")), Ok(None));
        assert_eq!(rule(Ok("")), Ok(None));
        assert_eq!(rule(Err(())), Err(ProxyProblem::SystemRead));
    }

    #[test]
    fn system_proxy_read_retries_once_and_keeps_the_second_result() {
        assert_eq!(
            proxy_error(std::iter::empty(), || Err(())),
            Some((
                "macOS proxy settings".to_owned(),
                "cannot read the system proxy",
                "set HTTP_PROXY and HTTPS_PROXY to your proxy address"
            ))
        );
        for second in [Ok("HTTPSEnable : 1".to_owned()), Err(())] {
            let mut answers = [Err(()), second.clone()].into_iter();
            assert_eq!(read_proxy_with_retry(|| answers.next().unwrap()), second);
            assert!(answers.next().is_none());
        }
        let mut once = [Ok(String::new())].into_iter();
        assert_eq!(
            read_proxy_with_retry(|| once.next().unwrap()),
            Ok(String::new())
        );
    }

    #[test]
    fn a_proxy_is_named_by_its_variable_and_no_proxy_is_honoured() {
        let none = || false;
        let set = environment(&[("HTTPS_PROXY", "http://user:pw@proxy.example.com:8080")]);
        assert_eq!(
            proxy_source(&set, &none, "api.example.com"),
            Some("HTTPS_PROXY")
        );
        for list in [
            "*",
            "api.example.com",
            ".example.com",
            "other.test, example.com",
        ] {
            let pairs = [
                ("HTTPS_PROXY", "http://proxy.example.com"),
                ("NO_PROXY", list),
            ];
            let env = environment(&pairs);
            assert_eq!(proxy_source(&env, &none, "api.example.com"), None, "{list}");
        }
        let pairs = [
            ("HTTPS_PROXY", "http://proxy.example.com"),
            ("no_proxy", "ample.com,"),
        ];
        let env = environment(&pairs);
        assert!(proxy_source(&env, &none, "api.example.com").is_some());
        assert_eq!(
            proxy_source(&environment(&[]), &|| true, "api.example.com"),
            Some("the system proxy settings")
        );
    }

    #[test]
    fn no_proxy_ports_match_the_request_authority() {
        let env = environment(&[("NO_PROXY", "example.com:8443")]);
        assert!(!bypassed(&env, "api.example.com"));
        assert!(!bypassed(&env, "api.example.com:443"));
        assert!(bypassed(&env, "api.example.com:8443"));
        assert!(!bypassed(&env, "other.test:8443"));
    }

    #[test]
    fn one_proxy_rule_reads_the_environment_before_the_system_settings() {
        const SYSTEM: &str = "<dictionary> {\n  ExceptionsList : <array> {\n    0 : *.local\n    1 : internal.example.com\n  }\n  ExcludeSimpleHostnames : 1\n  HTTPSEnable : 1\n  HTTPSPort : 8080\n  HTTPSProxy : system.example.com\n}\n";
        let system = || Ok(SYSTEM.to_owned());
        let rule = |pairs: &[(&str, &str)], scheme: &str, target: Option<&str>| {
            proxy_rule(scheme, target, &environment(pairs), &system)
        };
        let proxy = |address: &str| Ok(Some(format!("http://{address}")));
        let api = Some("api.example.com:443");
        assert_eq!(rule(&[], "https", api), proxy("system.example.com:8080"));
        for target in [
            "printer.local:443",
            "internal.example.com:443",
            "intranet:443",
        ] {
            assert_eq!(rule(&[], "https", Some(target)), Ok(None), "{target}");
        }
        assert_eq!(rule(&[], "http", api), Ok(None));
        assert_eq!(rule(&[("NO_PROXY", "other.test")], "https", api), Ok(None));
        let bare = [("HTTPS_PROXY", "proxy.example.com:3128")];
        assert_eq!(rule(&bare, "https", api), proxy("proxy.example.com:3128"));
        assert_eq!(rule(&bare, "http", api), Ok(None));
        let socks = [
            ("HTTPS_PROXY", "socks5://127.0.0.1:9"),
            ("NO_PROXY", "api.example.com"),
        ];
        assert_eq!(rule(&socks, "https", api), Ok(None));
        assert_eq!(rule(&socks, "https", None), Err(()));
        let all = [("ALL_PROXY", "http://proxy.example.com:1")];
        assert_eq!(rule(&all, "https", api), Err(()));
        let both = [all[0], ("https_proxy", "http://proxy.example.com:2")];
        assert_eq!(rule(&both, "https", api), proxy("proxy.example.com:2"));
        assert_eq!(
            proxy_rule("https", api, &environment(&[]), &|| Err(())),
            Err(())
        );
    }

    #[test]
    fn a_proxy_with_no_port_gets_the_port_of_the_scheme() {
        let system = || Ok(String::new());
        for value in [
            "http://proxy.example.com",
            "proxy.example.com",
            "proxy.example.com:",
            "http://proxy.example.com/",
        ] {
            for (scheme, name, port) in [("https", "https_proxy", 443), ("http", "http_proxy", 80)]
            {
                let pairs = [(name, value)];
                assert_eq!(
                    proxy_rule(scheme, None, &environment(&pairs), &system),
                    Ok(Some(format!("http://proxy.example.com:{port}"))),
                    "{scheme} {value}"
                );
            }
        }
    }

    #[test]
    fn proxy_names_that_urllib_reads_another_way_are_left_to_python() {
        let odd = |names: &[&str], system: bool| {
            let set: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
            odd_proxy_names(&set, &|| system)
        };
        assert!(odd(&["Https_Proxy"], false));
        assert!(odd(&["ftp_proxy"], true));
        assert!(!odd(&["ftp_proxy"], false));
        assert!(!odd(&["ftp_proxy", "https_proxy"], true));
        assert!(!odd(&["HTTPS_PROXY", "no_proxy", "PATH"], true));
    }

    #[test]
    fn system_exceptions_match_ranges_and_patterns() {
        const SYSTEM: &str = "<dictionary> {\n  ExceptionsList : <array> {\n    0 : 10.0.0.0/8\n    1 : 169.254/16\n    2 : 127.0.0.0/8\n    3 : 192.168.*\n    4 : *.corp*\n    5 : intranet-*\n    6 : *.local\n    7 : 172.16.1.1\n  }\n  HTTPEnable : 1\n  HTTPPort : 8080\n  HTTPProxy : system.example.com\n  HTTPSEnable : 1\n  HTTPSPort : 8080\n  HTTPSProxy : system.example.com\n}\n";
        let system = || Ok(SYSTEM.to_owned());
        let rule = |scheme: &str, target: &str| {
            proxy_rule(scheme, Some(target), &environment(&[]), &system)
        };
        for target in [
            "10.1.2.3",
            "10.1.2.3:8443",
            "169.254.7.7",
            "192.168.0.10",
            "api.corp.example.com",
            "intranet-wiki.example.com:443",
            "printer.local",
            "172.16.1.1",
        ] {
            assert_eq!(rule("https", target), Ok(None), "{target}");
        }
        assert_eq!(rule("http", "127.0.0.1:8080"), Ok(None));
        for target in ["11.1.2.3", "169.255.0.1", "local", "172.16.1.2"] {
            let proxy = Some("http://system.example.com:8080".to_owned());
            assert_eq!(rule("https", target), Ok(proxy), "{target}");
        }
    }

    #[test]
    fn an_empty_proxy_variable_is_not_a_setting() {
        const SYSTEM: &str = "HTTPSEnable : 1\nHTTPSPort : 8080\nHTTPSProxy : system.example.com\n";
        let system = || Ok(SYSTEM.to_owned());
        let env = environment(&[("HTTPS_PROXY", ""), ("NO_PROXY", "")]);
        assert_eq!(
            proxy_rule("https", Some("api.example.com"), &env, &system),
            Ok(Some("http://system.example.com:8080".to_owned()))
        );
    }

    #[test]
    fn a_system_proxy_with_only_no_proxy_is_left_to_python() {
        let only_bypass = |name: &str| (name == "NO_PROXY").then(|| "*".to_owned());
        assert!(hands_over(&only_bypass, &|| true, "eu.posthog.com"));
        assert!(!hands_over(&only_bypass, &|| false, "eu.posthog.com"));
        let both = |name: &str| match name {
            "NO_PROXY" => Some("*".to_owned()),
            "HTTPS_PROXY" => Some("http://proxy.example.invalid".to_owned()),
            _ => None,
        };
        assert!(!hands_over(&both, &|| true, "eu.posthog.com"));
    }

    #[test]
    fn a_first_hop_over_plain_http_is_refused_outside_loopback() {
        let error = NET
            .get_json("http://api.example.com/", &token(), None)
            .unwrap_err();
        assert!(error.message.contains("plain HTTP is refused"), "{error:?}");
    }

    #[test]
    fn only_a_calendar_link_is_read_over_plain_http() {
        // No such host: the calendar read tries it, every other read refuses it.
        let url = "http://calendar.invalid/work.ics";
        let tried = NET.get_calendar(url, None).unwrap_err();
        assert_eq!(tried.class, "URLError", "{tried:?}");
        let refused = NET.get_bytes(url, None).unwrap_err();
        assert!(
            refused.message.contains("plain HTTP is refused"),
            "{refused:?}"
        );
    }

    #[test]
    fn a_calendar_link_follows_a_relative_redirect() {
        let (base, server) = serve(vec![
            answer("302 Found", "Location: basic.ics\r\n", ""),
            answer("200 OK", "", "feed"),
        ]);
        let feed = NET.get_calendar(&format!("{base}/folder/start"), None);
        assert_eq!(feed.unwrap(), b"feed");
        assert!(server.join().unwrap()[1].starts_with("get /folder/basic.ics "));
    }

    #[test]
    fn a_downgrade_from_https_is_refused() {
        let error = http::redirect(
            "https://api.example.com/a",
            "http://api.example.com/b",
            &[],
            None,
        )
        .unwrap_err();
        assert!(error.message.contains("HTTPS to plain HTTP"));
    }

    #[test]
    fn a_redirect_to_a_host_outside_the_policy_is_not_followed() {
        let (base, server) = serve(vec![answer(
            "302 Found",
            "Location: https://example.org/next\r\n",
            "",
        )]);
        let allowed = vec!["example.com".to_owned()];
        let error = NET.get_json(&base, &[], Some(&allowed)).unwrap_err();
        assert!(error.message.contains("allowed_hosts"), "{error:?}");
        server.join().unwrap();
    }

    #[test]
    fn public_byte_reads_send_only_standard_headers() {
        let (base, server) = serve(vec![answer("200 OK", "", "public")]);
        assert_eq!(NET.get_bytes(&base, None).unwrap(), b"public");
        let requests = server.join().unwrap();
        let mut lines = requests[0].lines();
        assert_eq!(lines.next(), Some("get / http/1.1"));
        for header in lines.take_while(|line| !line.is_empty()) {
            let (name, value) = header.split_once(':').unwrap();
            let expected = match name {
                "host" => base.strip_prefix("http://").unwrap(),
                "user-agent" => "careerbrew",
                "accept" => "*/*",
                "accept-encoding" => "gzip",
                _ => panic!("unexpected header: {name}"),
            };
            assert_eq!(value.trim(), expected);
        }
    }

    #[test]
    fn sign_in_records_each_delay_before_the_next_poll() {
        for (first, second, expected) in [
            (
                String::new(),
                answer(
                    "400 Bad Request",
                    "",
                    r#"{"error":"authorization_pending"}"#,
                ),
                [5, 5],
            ),
            (
                answer(
                    "400 Bad Request",
                    "",
                    r#"{"error":"authorization_pending"}"#,
                ),
                answer("400 Bad Request", "", r#"{"error":"slow_down"}"#),
                [5, 10],
            ),
            (
                answer("503 Service Unavailable", "", ""),
                answer(
                    "400 Bad Request",
                    "",
                    r#"{"error":"authorization_pending"}"#,
                ),
                [5, 5],
            ),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let (send, polls) = std::sync::mpsc::channel();
            let server = thread::spawn(move || {
                for reply in [
                    first,
                    second,
                    answer(
                        "200 OK",
                        "",
                        r#"{"access_token": "synthetic-access", "refresh_token": "synthetic-refresh"}"#,
                    ),
                ] {
                    let mut stream = accept(&listener);
                    request(&mut stream);
                    send.send(()).unwrap();
                    stream.write_all(reply.as_bytes()).unwrap();
                }
            });
            let flow = OutlookDevice {
                device_code: "synthetic-device-code".to_owned(),
                user_code: "SYNTH000".to_owned(),
                verification_uri: String::new(),
                expires: Duration::from_secs(30),
                interval: Duration::from_secs(5),
            };
            let mut delays = Vec::new();
            let tokens = poll_token(&NET, &base, "synthetic-client", flow, None, |delay| {
                assert_eq!(polls.try_iter().count(), 1);
                delays.push(delay);
            })
            .unwrap();
            assert_eq!(tokens.refresh, "synthetic-refresh");
            assert_eq!(delays, expected.map(Duration::from_secs));
            server.join().unwrap();
            assert_eq!(polls.iter().count(), 1);
        }
    }

    #[test]
    fn a_refresh_with_no_answer_is_a_network_problem() {
        for error in [
            status_error(503, "Service Unavailable"),
            SourceError::new("URLError", "no route"),
            timed_out(),
        ] {
            let class = error.class;
            let said = sign_in_unreachable(error).message;
            let wanted = format!("could not reach Microsoft sign-in ({class})");
            assert!(said.contains(&wanted), "{said}");
        }
        let kept = sign_in_unreachable(SourceError::connector("synthetic refusal"));
        assert_eq!(kept.message, "synthetic refusal");
    }

    #[test]
    fn two_graph_reads_share_one_refresh_and_keep_the_rotated_token() {
        let meeting = |title: &str| {
            serde_json::json!({"value": [{
                "subject": title,
                "start": {"dateTime": "2026-10-19T09:00:00Z"},
                "end": {"dateTime": "2026-10-19T10:00:00Z"}
            }]})
            .to_string()
        };
        let (base, server) = serve(vec![
            answer(
                "200 OK",
                "",
                r#"{"access_token":"synthetic-access","refresh_token":"synthetic-rotated"}"#,
            ),
            answer("200 OK", "", &meeting("Focus time")),
            answer("200 OK", "", &meeting("Design review")),
        ]);
        let mut rotated = Vec::new();
        let mut fetch = |url: &str| {
            let bearer = kept_for_process(
                &NET,
                "keychain:synthetic-two-graph-reads",
                || {
                    refresh_grant(
                        &NET,
                        &format!("{base}/token"),
                        "synthetic-client",
                        "synthetic-old",
                        None,
                        |new| rotated.push(new.to_owned()),
                    )
                },
                || Ok(()),
            )?;
            NET.get_json(url, &[("Authorization", format!("Bearer {bearer}"))], None)
        };
        for title in ["Focus time", "Design review"] {
            let events = crate::calendar::graph_calendar(
                chrono::NaiveDate::from_ymd_opt(2026, 10, 19).unwrap(),
                crate::calendar::zone("UTC").unwrap(),
                &base,
                &mut fetch,
            )
            .unwrap();
            let titles: Vec<_> = events.iter().map(|event| event.title.as_str()).collect();
            assert_eq!(titles, [title]);
        }
        assert_eq!(rotated, ["synthetic-rotated"]);
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("post /token "), "{requests:?}");
        assert_eq!(
            requests
                .iter()
                .filter(|head| head.starts_with("post "))
                .count(),
            1
        );
        for request in &requests[1..] {
            assert!(request.starts_with("get /me/calendarview?"), "{request}");
            assert!(
                request.contains("authorization: bearer synthetic-access"),
                "{request}"
            );
        }
    }

    #[test]
    fn a_rate_limited_json_post_keeps_retry_after() {
        let (base, server) = serve(vec![answer(
            "429 Too Many Requests",
            "Retry-After: 120\r\n",
            "",
        )]);
        let error = NET
            .post_json(&base, &[], &serde_json::json!({}), None)
            .unwrap_err();
        assert_eq!(error.http_error_status(), Some(429));
        assert_eq!(error.retry_after_seconds, Some(120));
        server.join().unwrap();
    }

    #[test]
    fn a_post_keeps_the_error_status_when_the_response_body_is_cut_short() {
        let (base, server) = serve(vec![
            "HTTP/1.1 403 Forbidden\r\nTransfer-Encoding: chunked\r\n\r\n8\r\ncut".into(),
        ]);
        let error = NET.post_text(&base, &[], "{}", None).unwrap_err();
        assert_eq!(error.status, Some(403));
        server.join().unwrap();
    }

    #[test]
    fn a_redirect_after_a_post_is_not_followed() {
        let (base, server) = serve(vec![answer("302 Found", "Location: /next\r\n", "")]);
        let error = NET.post_form(&base, &[("a", "b")], None).unwrap_err();
        assert_eq!(error.status, Some(302));
        server.join().unwrap();
    }

    #[test]
    fn a_json_post_sends_its_body_and_reads_the_answer() {
        let (base, server) = serve(vec![answer("200 OK", "", "{\"results\": [[3]]}")]);
        let got = NET
            .post_json(
                &format!("{base}/query/"),
                &[("Authorization", "Bearer synthetic".to_owned())],
                &serde_json::json!({"query": "synthetic"}),
                None,
            )
            .unwrap();
        assert_eq!(got["results"][0][0], 3);
        let seen = server.join().unwrap().concat();
        assert!(seen.starts_with("post /query/ "), "{seen}");
        assert!(seen.contains("content-type: application/json"), "{seen}");
        assert!(seen.contains("authorization: bearer synthetic"), "{seen}");
    }

    #[test]
    fn a_body_over_the_bound_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let server = thread::spawn(move || {
            let mut stream = accept(&listener);
            request(&mut stream);
            let length = http::MAX_RESPONSE_BYTES + 1;
            // The client stops at the bound, so a later write can fail.
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n"
            );
            let _ = stream.write_all(&vec![b' '; length as usize]);
        });
        let error = NET.get_json(&base, &[], None).unwrap_err();
        assert_eq!(error.message, "response exceeds its bound");
        server.join().unwrap();
    }

    #[test]
    fn the_time_limit_covers_every_hop() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        // Each hop takes less than the limit; together they take more.
        let server = thread::spawn(move || {
            for _ in 0..3 {
                // A client that gave up early sends no further hop.
                let Some(mut stream) = accept_within(&listener, Duration::from_secs(2)) else {
                    return;
                };
                request(&mut stream);
                thread::sleep(Duration::from_millis(400));
                if stream
                    .write_all(answer("302 Found", "Location: /again\r\n", "").as_bytes())
                    .is_err()
                {
                    return;
                }
            }
        });
        let limited = NET.within(Duration::from_millis(900));
        let error = limited.get_json(&base, &[], None).unwrap_err();
        assert_eq!(error.class, "TimeoutError", "{error:?}");
        server.join().unwrap();
    }

    #[test]
    fn a_tool_over_its_time_limit_is_stopped() {
        let mut command = Command::new("sleep");
        command.arg("5");
        assert_eq!(
            run(command, None, Duration::from_millis(50)),
            Err(NoAnswer::Unfinished)
        );
        assert_eq!(
            run(Command::new("cat"), Some("in"), Duration::from_secs(5)),
            Ok((true, "in".to_owned()))
        );
    }

    #[test]
    fn a_secret_tool_has_a_minute_to_answer() {
        assert_eq!(SECRET_TOOL_LIMIT, Duration::from_secs(60));
        let late = tool_within("sh", &["-c", "sleep 1; echo x"], Duration::from_secs(3));
        assert_eq!(late.unwrap(), "x");
    }

    #[test]
    fn a_slow_secret_tool_is_not_a_tool_that_cannot_start() {
        let slow = tool_within("sleep", &["5"], Duration::from_millis(50)).unwrap_err();
        assert_eq!(slow.class, "TimeoutError", "{slow:?}");
        let none = tool_within("/nonexistent/security", &[], Duration::from_secs(5)).unwrap_err();
        assert_eq!(none.class, "OSError", "{none:?}");
    }

    #[test]
    fn a_plain_request_takes_the_proxy_and_login_urllib_takes() {
        let env = |value: &str| vec![("http_proxy".to_owned(), value.to_owned())];
        let route = |value: &str| plain_rule(&env(value), false, "h.example:80");
        assert_eq!(
            route("us%20er:p%40ss@proxy.example"),
            Ok(Some((
                "http://proxy.example:80".to_owned(),
                Some("us er:p@ss".to_owned())
            )))
        );
        assert_eq!(
            route("socks5://proxy.example:1"),
            Err(PlainProblem::Scheme("socks5".to_owned()))
        );
        assert_eq!(
            route("https://proxy.example"),
            Err(PlainProblem::Tls("https://proxy.example".to_owned()))
        );
        // A CGI process ignores the upper-case name.
        let upper = vec![("HTTP_PROXY".to_owned(), "proxy.example:1".to_owned())];
        assert_eq!(plain_rule(&upper, true, "h.example:80"), Ok(None));
    }

    #[test]
    fn an_address_is_cut_and_judged_as_urllib_does() {
        for (address, clean, failure) in [
            ("http://h.example/a?q=1#f", "http://h.example/a?q=1", None),
            ("http://h.example?q#f", "http://h.example/?q", None),
            ("http://h.example/a#b#f", "http://h.example/a#b", None),
            (
                "http://h.example/a b",
                "http://h.example/",
                Some("InvalidURL"),
            ),
            (
                "http://h.example/\u{e9}",
                "http://h.example/",
                Some("UnicodeEncodeError"),
            ),
            (
                "http://me@h.example/a",
                "http://h.example/",
                Some("URLError"),
            ),
        ] {
            let sent = urllib_url(address);
            assert_eq!(
                (sent.clean.as_str(), sent.failure),
                (clean, failure),
                "{address}"
            );
        }
    }
}
