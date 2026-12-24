//! The work feed's HTTP transport (#1281): recorded fixtures under
//! `CAREERBREW_HTTP_FIXTURES`, or the network. It ports the request rules of
//! `connectors.http_json` and `msauth.py`: the host policy before each hop, no
//! token on a redirect to another address, and a time limit per source.

use crate::{http, Result, SourceError};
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
        match self {
            Self::Recorded(root) => http::get_json(root, url, allowed),
            Self::Network { deadline } => {
                let mut all = vec![("Accept", "application/json".to_owned())];
                for (name, value) in headers {
                    match all.iter_mut().find(|(have, _)| have == name) {
                        Some(slot) => slot.1 = value.clone(),
                        None => all.push((name, value.clone())),
                    }
                }
                let (code, reason, body) = request(url, &all, None, *deadline, allowed, None)?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(serde_json::from_slice(&body)?)
            }
        }
    }

    /// Fetch a non-JSON response through the same host and redirect checks.
    pub fn get_bytes(&self, url: &str, allowed: Option<&[String]>) -> Result<Vec<u8>> {
        match self {
            Self::Recorded(root) => http::get_bytes(root, url, allowed),
            Self::Network { deadline } => {
                let (code, reason, body) = request(url, &[], None, *deadline, allowed, None)?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(body)
            }
        }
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
                let (code, reason, bytes) =
                    request(url, &headers, None, *deadline, allowed, Some(page))?;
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
            && (proxy_for_scheme("https").is_err() || proxy_for_scheme("http").is_err())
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
        match self {
            Self::Recorded(root) => http::posted(root, url, allowed),
            Self::Network { deadline } => {
                let mut all = vec![
                    ("Accept", "application/json".to_owned()),
                    ("Content-Type", "application/json".to_owned()),
                ];
                all.extend(headers.iter().cloned());
                let (code, reason, data) =
                    request(url, &all, Some(text), *deadline, allowed, None)?;
                if !(200..300).contains(&code) {
                    return Err(status_error(code, &reason));
                }
                Ok(data)
            }
        }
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
                let form = fields
                    .iter()
                    .map(|(key, value)| format!("{key}={}", form_encode(value)))
                    .collect::<Vec<_>>()
                    .join("&");
                let headers = [
                    ("Accept", "application/json".to_owned()),
                    (
                        "Content-Type",
                        "application/x-www-form-urlencoded".to_owned(),
                    ),
                ];
                let (code, reason, body) =
                    request(url, &headers, Some(&form), *deadline, allowed, None)?;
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

fn status_error(code: u16, reason: &str) -> SourceError {
    SourceError {
        class: "HTTPError",
        message: format!("HTTP Error {code}: {reason}"),
        status: Some(code),
    }
}

fn timed_out() -> SourceError {
    SourceError::new("TimeoutError", "source read timed out")
}

/// True when `NO_PROXY` names the host: `*`, the host itself, or a domain
/// above it.
fn bypassed(env: &dyn Fn(&str) -> Option<String>, host: &str) -> bool {
    ["no_proxy", "NO_PROXY"]
        .iter()
        .filter_map(|name| env(name))
        .any(|list| {
            list.split(',').map(str::trim).any(|entry| {
                if entry == "*" {
                    return true;
                }
                let name = entry
                    .rsplit_once(':')
                    .filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
                    .map_or(entry, |(name, _)| name)
                    .trim_start_matches('.')
                    .to_ascii_lowercase();
                !name.is_empty() && (host == name || host.ends_with(&format!(".{name}")))
            })
        })
}

fn proxy_env(lower: &str, upper: &str) -> Option<String> {
    std::env::var(lower)
        .ok()
        .or_else(|| std::env::var(upper).ok())
        .filter(|value| !value.is_empty())
}

/// HTTP proxies use an absolute URL for plain HTTP and a tunnel for HTTPS.
/// Unsupported configuration hands over before any request.
fn proxy_for_scheme(scheme: &str) -> std::result::Result<Option<ureq::Proxy>, ()> {
    if system_proxy()
        || proxy_env("all_proxy", "ALL_PROXY").is_some()
        || PROXY_VARS
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| value.to_str().is_none()))
    {
        return Err(());
    }
    let value = if scheme == "https" {
        proxy_env("https_proxy", "HTTPS_PROXY")
    } else if std::env::var_os("REQUEST_METHOD").is_some() {
        // urllib ignores uppercase HTTP_PROXY in a CGI environment.
        std::env::var("http_proxy")
            .ok()
            .filter(|value| !value.is_empty())
    } else {
        proxy_env("http_proxy", "HTTP_PROXY")
    };
    let Some(value) = value else {
        return Ok(None);
    };
    let authority = value.strip_prefix("http://").ok_or(())?;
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
    let url = http::parse_url(&format!("http://{proxy_host}")).map_err(|_| ())?;
    if url.scheme != "http"
        || url.path != "/"
        || !url
            .host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        || ["no_proxy", "NO_PROXY"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| value.to_str().is_none()))
        || proxy_env("no_proxy", "NO_PROXY")
            .as_deref()
            .is_some_and(|list| {
                list != "*"
                    && list.split(',').map(str::trim).any(|host| {
                        !host
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                    })
            })
    {
        return Err(());
    }
    ureq::Proxy::new(value).map(Some).map_err(|_| ())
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

/// True when the macOS system settings turn on a proxy, or `scutil` cannot
/// say. Read once in a process.
fn system_proxy() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !cfg!(target_os = "macos") {
            return false;
        }
        let mut command = Command::new("/usr/sbin/scutil");
        command.arg("--proxy");
        match run(command, None, SCUTIL_LIMIT) {
            Ok((true, text)) => text
                .lines()
                .any(|line| matches!(line.trim(), "HTTPEnable : 1" | "HTTPSEnable : 1")),
            _ => true,
        }
    })
}

/// Why a tool gave no answer.
#[derive(Debug, PartialEq, Eq)]
enum NoAnswer {
    /// It could not be started.
    Start,
    /// It started and did not finish in time; it is then stopped.
    Unfinished,
}

/// Run a tool and give it `limit`: (success, stdout).
fn run(
    mut command: Command,
    input: Option<&str>,
    limit: Duration,
) -> std::result::Result<(bool, String), NoAnswer> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().map_err(|_| NoAnswer::Start)?;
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
        let _ = stdout.read_to_end(&mut text);
        let _ = send.send(text);
    });
    let end = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(NoAnswer::Unfinished);
            }
        }
    };
    let text = receive
        .recv_timeout(end.saturating_duration_since(Instant::now()))
        .map_err(|_| NoAnswer::Unfinished)?;
    Ok((
        status.success(),
        String::from_utf8_lossy(&text).into_owned(),
    ))
}

/// The absolute target of a `Location` header; None for a form this client
/// does not follow.
fn target(source: &str, location: &str) -> Option<String> {
    if location.contains("://") {
        return Some(location.to_owned());
    }
    if !location.starts_with('/') || location.starts_with("//") {
        return None;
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

/// One request and its redirects: (status, reason, body). A POST is not
/// redirected.
fn request(
    url: &str,
    headers: &[(&str, String)],
    body: Option<&str>,
    deadline: Option<Instant>,
    allowed: Option<&[String]>,
    public: Option<PublicPage>,
) -> Result<(u16, String, Vec<u8>)> {
    http::check_host(url, allowed)?;
    let mut url = url.to_owned();
    let names = headers
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect::<Vec<_>>();
    for _ in 0..=http::MAX_REDIRECTS {
        let parsed = http::parse_url(&url)?;
        let proxy = if public.is_some() {
            None
        } else {
            proxy_for_scheme(&parsed.scheme).map_err(|()| {
                SourceError::connector("the configured proxy needs the Python transport")
            })?
        };
        let host = &parsed.host;
        if public.is_none()
            && parsed.scheme != "https"
            && !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1")
        {
            return Err(SourceError::connector(format!(
                "plain HTTP is refused, so {host} was not read (fix: use an https address)"
            )));
        }
        let mut limit = Duration::from_secs(http::TIMEOUT_SECONDS);
        if let Some(end) = deadline {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(timed_out());
            }
            limit = limit.min(left);
        }
        let mut builder = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout(limit);
        if let Some(page) = public {
            let addresses = (page.resolve)(&parsed)?;
            builder = builder.resolver(move |_: &str| Ok(addresses.clone()));
        }
        if let Some(proxy) = proxy {
            let bypass = |name: &str| {
                if name == "no_proxy" {
                    proxy_env("no_proxy", "NO_PROXY")
                } else {
                    None
                }
            };
            if !bypassed(&bypass, host) {
                builder = builder.proxy(proxy);
            }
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
                return Err(SourceError::new(
                    "URLError",
                    format!("{host} could not be reached ({})", error.kind()),
                ));
            }
        };
        let code = response.status();
        let reason = response.status_text().trim().to_owned();
        if (300..400).contains(&code) && body.is_none() {
            if let Some(next) = response.header("location").and_then(|location| {
                if public.is_some() {
                    return ::url::Url::parse(&url)
                        .ok()?
                        .join(location)
                        .ok()
                        .map(Into::into);
                }
                target(&url, location)
            }) {
                url = http::redirect(&url, &next, &names, allowed)?;
                continue;
            }
        }
        let mut data = Vec::new();
        response
            .into_reader()
            .take(public.map_or(http::MAX_RESPONSE_BYTES + 1, |page| page.max_bytes as u64))
            .read_to_end(&mut data)
            .map_err(|_| {
                if deadline.is_some_and(|end| Instant::now() >= end) {
                    timed_out()
                } else {
                    SourceError::new("OSError", format!("{host} answer was cut off"))
                }
            })?;
        if data.len() as u64 > http::MAX_RESPONSE_BYTES {
            return Err(SourceError::new("OSError", "response exceeds its bound"));
        }
        return Ok((code, reason, data));
    }
    Err(SourceError::connector("too many redirects"))
}

fn check_backend(kind: &str) -> Result<()> {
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
    Err(SourceError::new(
        "SecretError",
        format!("secret backend {kind} is not allowed by plugin policy (allowed: {allowed})"),
    ))
}

fn user() -> Result<String> {
    ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        // `getpass.getuser` then asks the user database.
        .or_else(|| {
            let mut command = Command::new("/usr/bin/id");
            command.arg("-un");
            match run(command, None, SECRET_TOOL_LIMIT) {
                Ok((true, text)) if !text.trim().is_empty() => Some(text.trim().to_owned()),
                _ => None,
            }
        })
        .ok_or_else(|| SourceError::new("SecretError", "cannot name the current user"))
}

/// A secret tool's answer, empty when it has none. A tool that cannot start
/// (`OSError`) or does not answer in time (`TimeoutError`) is not a missing
/// secret.
fn tool(name: &str, args: &[&str]) -> Result<String> {
    tool_within(name, args, SECRET_TOOL_LIMIT)
}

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
    let kind = careerbrew_vault::secrets::backend_of(reference)?;
    check_backend(kind)?;
    let value = match kind {
        "env" => std::env::var(&reference[4..]).unwrap_or_default(),
        "keychain" => tool(
            "security",
            &[
                "find-generic-password",
                "-s",
                &reference[9..],
                "-a",
                &user()?,
                "-w",
            ],
        )?,
        _ => tool("op", &["read", reference])?,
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
    let deadline = Instant::now() + flow.expires;
    let mut interval = flow.interval;
    let url = outlook_form_url(tenant, "token");
    let fields = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("client_id", client),
        ("device_code", flow.device_code.as_str()),
    ];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let answer = transport
            .within(remaining.min(Duration::from_secs(30)))
            .post_form(&url, &fields, allowed);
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
            Err(error) if matches!(error.class, "URLError" | "OSError" | "TimeoutError") => {}
            Err(error) => return Err(error),
        }
        if Instant::now() + interval > deadline {
            return Err(SourceError::connector("outlook: sign-in did not finish: the code expired (fix: run `careerbrew connect outlook` again)"));
        }
        std::thread::sleep(interval);
    }
}

fn outlook_form_url(tenant: &str, leaf: &str) -> String {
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
    let reference = crate::text(crate::field(cfg, "token"));
    if crate::text(crate::field(cfg, "auth")) != "device" {
        return secret(&reference);
    }
    // Recorded answers are one test's own: no token outlives them.
    let cache = matches!(transport, Transport::Network { .. });
    if cache {
        if let Ok(tokens) = access_tokens().lock() {
            if let Some((token, until)) = tokens.get(&reference) {
                if Instant::now() < *until {
                    return Ok(token.clone());
                }
            }
        }
    }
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
    let refresh = secret(&reference)?;
    let answer = transport.post_form(
        &url,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &client),
            ("refresh_token", &refresh),
            ("scope", SCOPES),
        ],
        allowed,
    )?;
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
    if let Some(service) = reference.strip_prefix("keychain:") {
        if !new.is_empty() {
            // Microsoft rotates it. With a locked Keychain the old one still
            // works, so this read goes on.
            let _ = store_keychain(service, &new);
        }
    }
    if cache {
        let seconds = crate::field(&answer, "expires_in")
            .and_then(Value::as_f64)
            .unwrap_or(3600.0);
        let until = Instant::now()
            + Duration::from_secs_f64((seconds - EARLY_SECONDS).clamp(0.0, 86_400.0));
        if let Ok(mut tokens) = access_tokens().lock() {
            tokens.insert(reference, (token.clone(), until));
        }
    }
    careerbrew_setup::oauth::write_reconnect(false)?;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        stream.read_exact(&mut vec![0; length]).unwrap();
        head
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
            "other.test, example.com:443",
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
}
