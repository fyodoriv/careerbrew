//! A bounded JSON POST client and a scripted fixture server.
//!
//! The client is the native counterpart of `urllib.request.urlopen` for the
//! model request boundary. `ureq` (rustls with ring) speaks HTTP and HTTPS
//! and reads chunked replies. This module follows redirects itself, with
//! the rules of urllib's `HTTPRedirectHandler`, so the connector policy of
//! `connectors.open_with_redirect_policy` applies to each hop.
//!
//! HTTPS trusts the bundled Mozilla roots and, like OpenSSL under Python,
//! the PEM certificates in `SSL_CERT_FILE` when that variable is set.

use crate::models::{local_url, TransportError};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The response size the client reads before it stops.
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
/// urllib's `HTTPRedirectHandler.max_repeats` and `max_redirections`.
const MAX_REPEATS: usize = 4;
const MAX_REDIRECTIONS: usize = 10;
const LOOP_MESSAGE: &str = "The HTTP server returned a redirect error that would lead to an infinite loop.\nThe last 30x error message was:\n";
/// The codes urllib's redirect handler takes.
const REDIRECT_CODES: [u16; 5] = [301, 302, 303, 307, 308];

/// Which redirect rules apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redirects {
    /// `urllib.request.urlopen`: the default handler only.
    Default,
    /// `connectors.open_with_redirect_policy`: the default handler after the
    /// models check (a corporate local route stays local), no HTTPS
    /// downgrade, and no token to another origin.
    Policy { local_only: bool },
}

fn tls_config() -> Arc<rustls::ClientConfig> {
    use rustls::pki_types::pem::PemObject;
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(file) = std::env::var_os("SSL_CERT_FILE").filter(|file| !file.is_empty()) {
        if let Ok(certificates) = rustls::pki_types::CertificateDer::pem_file_iter(file) {
            for certificate in certificates.flatten() {
                let _ = roots.add(certificate);
            }
        }
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
}

fn io_source(error: &ureq::Transport) -> Option<std::io::ErrorKind> {
    let mut source = std::error::Error::source(error);
    while let Some(inner) = source {
        if let Some(io) = inner.downcast_ref::<std::io::Error>() {
            return Some(io.kind());
        }
        source = inner.source();
    }
    None
}

fn timed_out(kind: Option<std::io::ErrorKind>) -> bool {
    matches!(
        kind,
        Some(std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
    )
}

/// urllib raises `URLError` for a failure before the request is sent, and a
/// bare `OSError` or `TimeoutError` while it reads the reply.
fn transport_error(error: &ureq::Transport) -> TransportError {
    let kind = io_source(error);
    if error.kind() == ureq::ErrorKind::Io {
        return if timed_out(kind) {
            TransportError::Timeout("timed out".into())
        } else {
            TransportError::Os(kind.map_or_else(|| "I/O error".into(), |kind| kind.to_string()))
        };
    }
    let reason = match kind {
        Some(std::io::ErrorKind::ConnectionRefused) => "Connection refused".to_owned(),
        Some(kind) => kind.to_string(),
        None => error.kind().to_string(),
    };
    TransportError::Url {
        reason,
        timeout: timed_out(kind),
    }
}

/// `connectors._origin`: scheme, host and port (the default one if absent).
fn origin(url: &url::Url) -> (String, String, Option<u16>) {
    (
        url.scheme().to_ascii_lowercase(),
        url.host_str().unwrap_or("").to_ascii_lowercase(),
        url.port_or_known_default(),
    )
}

fn header_location(response: &ureq::Response) -> Option<String> {
    response
        .header("location")
        .or_else(|| response.header("uri"))
        .map(str::to_owned)
}

/// One hop of urllib's `http_error_302`: the next URL, or the error urllib
/// raises instead. Of `connectors._PLAIN_HEADERS`, this client sends only
/// `Content-Type`; `token` marks the one header that may not move to
/// another origin.
#[allow(clippy::too_many_arguments)]
fn next_hop(
    current: &str,
    code: u16,
    phrase: &str,
    location: Option<String>,
    post: bool,
    token: bool,
    redirects: Redirects,
    visited: &mut HashMap<String, usize>,
) -> Result<String, TransportError> {
    let Some(location) = location else {
        return Err(TransportError::Http(code, phrase.to_owned()));
    };
    let scheme = location
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .filter(|scheme| {
            !scheme.is_empty()
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        })
        .unwrap_or_default();
    if !["http", "https", "ftp", ""].contains(&scheme.as_str()) {
        return Err(TransportError::Http(
            code,
            format!("{phrase} - Redirection to url '{location}' is not allowed"),
        ));
    }
    let base = url::Url::parse(current).map_err(|_| TransportError::Value("bad URL".into()))?;
    let next = base
        .join(&location)
        .map_err(|_| TransportError::Value("bad redirect URL".into()))?;
    let new = next.to_string();
    if let Redirects::Policy { local_only } = redirects {
        if local_only && !local_url(&new) {
            return Err(TransportError::Url {
                reason: "corporate local model redirect must stay on this machine".into(),
                timeout: false,
            });
        }
        let (old, moved) = (origin(&base), origin(&next));
        if old.0 == "https" && moved.0 != "https" {
            return Err(TransportError::Url {
                reason: format!("redirect from HTTPS to plain HTTP refused ({})", moved.1),
                timeout: false,
            });
        }
        if old != moved && token {
            return Err(TransportError::Url {
                reason: format!(
                    "redirect to another address refused for a request that carries a token ({})",
                    moved.1
                ),
                timeout: false,
            });
        }
    }
    // A POST follows 301, 302 and 303 as a GET; urllib refuses 307 and 308.
    if post && !matches!(code, 301..=303) {
        return Err(TransportError::Http(code, phrase.to_owned()));
    }
    let seen = visited.get(&new).copied().unwrap_or(0);
    if seen >= MAX_REPEATS || visited.len() >= MAX_REDIRECTIONS {
        return Err(TransportError::Http(
            code,
            format!("{LOOP_MESSAGE}{phrase}"),
        ));
    }
    visited.insert(new.clone(), seen + 1);
    Ok(new)
}

/// When `CAREERBREW_MODEL_SERVERS` is set, a model request goes only to a
/// `host:port` it lists. The tests set it, so that they never reach the
/// machine's own model (#1382). Unset, which is the default, allows all.
fn declared(url: &str, servers: Option<&str>) -> bool {
    let Some(servers) = servers else { return true };
    url::Url::parse(url).is_ok_and(|url| {
        let (_, host, port) = origin(&url);
        port.is_some_and(|port| {
            let server = format!("{host}:{port}");
            servers.split(',').any(|item| item.trim() == server)
        })
    })
}

/// POST one JSON body and return the reply body. A final status outside
/// 2xx is `Http(code, reason)`, like urllib's `HTTPError`.
pub fn post(
    url: &str,
    body: &Value,
    authorization: Option<&str>,
    timeout: Duration,
    redirects: Redirects,
) -> Result<Vec<u8>, TransportError> {
    let payload = serde_json::to_vec(body)
        .map_err(|_| TransportError::Value("payload is not JSON".into()))?;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(timeout)
        .tls_config(tls_config())
        .build();
    let mut current = url.to_owned();
    let mut post = true;
    let mut visited = HashMap::new();
    let servers = std::env::var("CAREERBREW_MODEL_SERVERS").ok();
    loop {
        // What a machine with no model server answers.
        if !declared(&current, servers.as_deref()) {
            return Err(TransportError::Url {
                reason: "Connection refused".into(),
                timeout: false,
            });
        }
        let mut request = if post {
            agent.post(&current).set("Content-Type", "application/json")
        } else {
            agent.get(&current)
        };
        if let Some(value) = authorization {
            request = request.set("Authorization", value);
        }
        let sent = if post {
            request.send_bytes(&payload)
        } else {
            request.call()
        };
        let response = match sent {
            Ok(response) => response,
            Err(ureq::Error::Status(code, response)) => {
                // `http.client` strips the reason phrase.
                return Err(TransportError::Http(
                    code,
                    response.status_text().trim().to_owned(),
                ));
            }
            Err(ureq::Error::Transport(error)) => return Err(transport_error(&error)),
        };
        let code = response.status();
        if (200..300).contains(&code) {
            let mut raw = Vec::new();
            response
                .into_reader()
                .take(MAX_RESPONSE_BYTES as u64)
                .read_to_end(&mut raw)
                .map_err(|error| match error.kind() {
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
                        TransportError::Timeout("timed out".into())
                    }
                    kind => TransportError::Os(kind.to_string()),
                })?;
            return Ok(raw);
        }
        let phrase = response.status_text().trim().to_owned();
        if !REDIRECT_CODES.contains(&code) {
            return Err(TransportError::Http(code, phrase));
        }
        current = next_hop(
            &current,
            code,
            &phrase,
            header_location(&response),
            post,
            authorization.is_some(),
            redirects,
            &mut visited,
        )?;
        post = false;
    }
}

/// One request the fixture server saw.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub authorization: Option<String>,
    pub content_type: Option<String>,
    pub body: Option<Value>,
}

/// One scripted reply: a status and a JSON body, or whole raw reply bytes
/// in which `{port}` names the fixture's own port.
#[derive(Clone, Debug)]
pub enum Reply {
    Json(u16, Vec<u8>),
    Raw(Vec<u8>),
}

impl From<(u16, Vec<u8>)> for Reply {
    fn from((status, body): (u16, Vec<u8>)) -> Self {
        Self::Json(status, body)
    }
}

type Responder = Box<dyn Fn(&Seen) -> Reply + Send>;

struct Shared {
    responder: Option<Responder>,
    replies: Vec<Reply>,
    seen: Vec<Seen>,
    stop: bool,
}

/// A scripted chat-completion server on 127.0.0.1 and a free OS port.
pub struct Fixture {
    pub port: u16,
    tls: bool,
    shared: Arc<Mutex<Shared>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        404 => "Not Found",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

fn serve_one<S: Read + Write>(stream: &mut S, port: u16, shared: &Arc<Mutex<Shared>>) {
    let mut raw = Vec::new();
    let mut buffer = [0u8; 4096];
    let header_end = loop {
        if let Some(at) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(count) => raw.extend_from_slice(&buffer[..count]),
        }
    };
    let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
    let mut headers = Vec::new();
    for line in head.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    let length = header("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = raw[header_end + 4..].to_vec();
    while body.len() < length {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => body.extend_from_slice(&buffer[..count]),
        }
    }
    body.truncate(length);
    let mut request_line = head.lines().next().unwrap_or("").split_whitespace();
    let method = request_line.next().unwrap_or("").to_owned();
    let path = request_line.next().unwrap_or("").to_owned();
    let reply = {
        let mut state = shared.lock().expect("fixture lock");
        let request = Seen {
            method,
            path,
            authorization: header("authorization"),
            content_type: header("content-type"),
            body: serde_json::from_slice(&body).ok(),
        };
        if let Some(reply) = &state.responder {
            reply(&request)
        } else {
            state.seen.push(request);
            if state.replies.is_empty() {
                Reply::Json(500, b"{}".to_vec())
            } else {
                state.replies.remove(0)
            }
        }
    };
    let bytes = match reply {
        Reply::Json(status, reply) => {
            let mut bytes = format!(
                "HTTP/1.0 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                reason(status),
                reply.len()
            )
            .into_bytes();
            bytes.extend_from_slice(&reply);
            bytes
        }
        Reply::Raw(raw) => String::from_utf8_lossy(&raw)
            .replace("{port}", &port.to_string())
            .into_bytes(),
    };
    let _ = stream.write_all(&bytes);
    let _ = stream.flush();
}

fn server_config(certificate: &Path, key: &Path) -> std::io::Result<Arc<rustls::ServerConfig>> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let invalid = |_| std::io::Error::new(std::io::ErrorKind::InvalidData, "bad fixture PEM");
    let chain = CertificateDer::pem_file_iter(certificate)
        .map_err(invalid)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(invalid)?;
    let key = PrivateKeyDer::from_pem_file(key).map_err(invalid)?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| std::io::Error::other("TLS versions"))?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|_| std::io::Error::other("fixture certificate"))?;
    Ok(Arc::new(config))
}

impl Fixture {
    pub fn start<R: Into<Reply>>(replies: Vec<R>) -> std::io::Result<Self> {
        Self::launch(replies, None, None)
    }

    /// The same server behind TLS with a PEM certificate and key.
    pub fn start_tls<R: Into<Reply>>(
        replies: Vec<R>,
        certificate: &Path,
        key: &Path,
    ) -> std::io::Result<Self> {
        Self::launch(replies, Some(server_config(certificate, key)?), None)
    }

    /// Answer requests on demand without retaining prompts or credentials.
    pub fn respond(handler: impl Fn(&Seen) -> Reply + Send + 'static) -> std::io::Result<Self> {
        Self::launch(Vec::<Reply>::new(), None, Some(Box::new(handler)))
    }

    fn launch<R: Into<Reply>>(
        replies: Vec<R>,
        tls: Option<Arc<rustls::ServerConfig>>,
        responder: Option<Responder>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Mutex::new(Shared {
            responder,
            replies: replies.into_iter().map(Into::into).collect(),
            seen: Vec::new(),
            stop: false,
        }));
        let owner = Arc::clone(&shared);
        let secure = tls.is_some();
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if owner.lock().expect("fixture lock").stop {
                    break;
                }
                let Ok(mut stream) = stream else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                match &tls {
                    None => {
                        serve_one(&mut stream, port, &owner);
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                    Some(config) => {
                        let Ok(connection) = rustls::ServerConnection::new(Arc::clone(config))
                        else {
                            continue;
                        };
                        let mut wrapped = rustls::StreamOwned::new(connection, stream);
                        serve_one(&mut wrapped, port, &owner);
                        wrapped.conn.send_close_notify();
                        let _ = wrapped.flush();
                        let _ = wrapped.sock.shutdown(Shutdown::Both);
                    }
                }
            }
        });
        Ok(Self {
            port,
            tls: secure,
            shared,
            thread: Some(thread),
        })
    }

    pub fn url(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://127.0.0.1:{}/v1", self.port)
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.shared.lock().expect("fixture lock").seen.clone()
    }

    pub fn close(&mut self) {
        self.shared.lock().expect("fixture lock").stop = true;
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.close();
    }
}

/// A port that was free a moment ago and has nothing listening now.
pub fn closed_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}
