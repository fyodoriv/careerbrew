//! One GET through a proxy the way `http.client` sends it, for the two shapes
//! `ureq` cannot send (#2327): a TLS proxy for a plain request, and an
//! address that holds a user name.

use crate::{http, Result, SourceError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The proxy of one request.
pub(crate) struct Route {
    /// `host:port` of the proxy.
    pub server: String,
    /// The proxy speaks TLS.
    pub tls: bool,
    /// `user:password` of the proxy.
    pub login: Option<String>,
}

pub(crate) struct Answer {
    pub code: u16,
    pub reason: String,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

fn unreached(why: impl std::fmt::Display) -> SourceError {
    SourceError::new(
        "URLError",
        format!("<urlopen error the proxy did not answer ({why})>"),
    )
}

fn cut_off(_: std::io::Error) -> SourceError {
    SourceError::new("OSError", "the proxy answer was cut off")
}

fn left(end: Instant) -> std::io::Result<Duration> {
    Some(end.saturating_duration_since(Instant::now()))
        .filter(|left| !left.is_zero())
        .ok_or_else(|| std::io::ErrorKind::TimedOut.into())
}

/// A socket whose reads and writes all end by `end`, however slow the peer.
struct Timed {
    socket: TcpStream,
    end: Instant,
}

impl Read for Timed {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.socket.set_read_timeout(Some(left(self.end)?))?;
        self.socket.read(into)
    }
}

impl Write for Timed {
    fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
        self.socket.set_write_timeout(Some(left(self.end)?))?;
        self.socket.write(from)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.socket.flush()
    }
}

/// The name the certificate has to hold: an IPv6 address travels to here
/// under an alias (`tunnel_address`).
fn certified(host: &str) -> String {
    host.strip_suffix(".ipv6.invalid")
        .and_then(|alias| u128::from_str_radix(alias.get(..32)?, 16).ok())
        .map_or_else(
            || host.to_owned(),
            |bits| std::net::Ipv6Addr::from(bits).to_string(),
        )
}

fn connect(route: &Route, end: Instant) -> Result<Box<dyn Stream>> {
    let limit = left(end).map_err(unreached)?;
    let addresses = crate::transport::resolve(&route.server).map_err(unreached)?;
    let mut last = None;
    let socket = addresses
        .iter()
        .find_map(|address| {
            TcpStream::connect_timeout(address, limit)
                .map_err(|error| last = Some(error.kind()))
                .ok()
        })
        .ok_or_else(|| unreached(last.map_or_else(|| "no address".into(), |k| format!("{k}"))))?;
    let socket = Timed { socket, end };
    if !route.tls {
        return Ok(Box::new(socket));
    }
    // The system's trust roots, as `ureq` and Python's `ssl` take them.
    let mut roots = rustls::RootCertStore::empty();
    for certificate in rustls_native_certs::load_native_certs().unwrap_or_default() {
        // A root this library cannot read is left out.
        let _ = roots.add(certificate);
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(unreached)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let host = route.server.rsplit_once(':').map_or("", |(host, _)| host);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let name = rustls::pki_types::ServerName::try_from(certified(host)).map_err(unreached)?;
    let session = rustls::ClientConnection::new(Arc::new(config), name).map_err(unreached)?;
    Ok(Box::new(rustls::StreamOwned::new(session, socket)))
}

/// GET `url`, as written, through `route`. An `https://` address is only
/// asked for its tunnel: `urllib` puts the user name in the name it then
/// checks the certificate against, so no answer of it is ever read.
pub(crate) fn get(
    route: &Route,
    url: &str,
    headers: &[(&str, String)],
    deadline: Option<Instant>,
) -> Result<Answer> {
    let mut limit = Duration::from_secs(http::TIMEOUT_SECONDS);
    if let Some(end) = deadline {
        limit = limit.min(end.saturating_duration_since(Instant::now()));
        if limit.is_zero() {
            return Err(unreached("timed out"));
        }
    }
    // What `http.client` refuses to put in a request line.
    if url.chars().any(|c| c <= ' ' || c == '\u{7f}') {
        return Err(SourceError::new(
            "InvalidURL",
            "the address cannot be requested",
        ));
    }
    if !url.is_ascii() {
        return Err(SourceError::new(
            "UnicodeEncodeError",
            "the address is not ASCII",
        ));
    }
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let tunnel = scheme.eq_ignore_ascii_case("https");
    let mut head = if tunnel {
        let host = netloc.rsplit_once('@').map_or(netloc, |(_, host)| host);
        let port = if host.contains(':') { "" } else { ":443" };
        format!("CONNECT {netloc}{port} HTTP/1.1\r\nHost: {netloc}{port}\r\n")
    } else {
        let mut head = format!("GET {url} HTTP/1.1\r\nHost: {netloc}\r\n");
        head.push_str("Accept-Encoding: identity\r\nConnection: close\r\n");
        if !headers.iter().any(|(name, _)| *name == "User-Agent") {
            head.push_str("User-Agent: careerbrew\r\n");
        }
        for (name, value) in headers {
            if value.contains(['\r', '\n']) {
                return Err(SourceError::new("ValueError", "invalid header value"));
            }
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head
    };
    if let Some(login) = &route.login {
        use base64::Engine as _;
        let coded = base64::engine::general_purpose::STANDARD.encode(login);
        head.push_str(&format!("Proxy-Authorization: Basic {coded}\r\n"));
    }
    head.push_str("\r\n");
    let mut stream = connect(route, Instant::now() + limit)?;
    stream.write_all(head.as_bytes()).map_err(unreached)?;
    stream.flush().map_err(unreached)?;
    let answer = read(&mut BufReader::new(stream), tunnel)?;
    if tunnel {
        return Err(unreached(format!("tunnel {}", answer.code)));
    }
    Ok(answer)
}

fn line(from: &mut impl BufRead) -> Result<String> {
    let mut bytes = Vec::new();
    // `http.client` takes lines up to this long.
    from.by_ref()
        .take(65_537)
        .read_until(b'\n', &mut bytes)
        .map_err(unreached)?;
    if bytes.is_empty() || bytes.len() > 65_536 {
        return Err(unreached("no HTTP answer"));
    }
    Ok(String::from_utf8_lossy(&bytes)
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

fn read(from: &mut impl BufRead, head_only: bool) -> Result<Answer> {
    let (code, reason, fields) = loop {
        let status = line(from)?;
        let mut words = status.splitn(3, ' ');
        let version = words.next().unwrap_or_default();
        let code = words.next().and_then(|code| code.parse::<u16>().ok());
        let (true, Some(code)) = (version.starts_with("HTTP/"), code) else {
            return Err(unreached("no HTTP answer"));
        };
        let reason = words.next().unwrap_or_default().trim().to_owned();
        let mut fields = Vec::new();
        loop {
            let field = line(from)?;
            if field.is_empty() {
                break;
            }
            if fields.len() == 100 {
                return Err(unreached("too many headers"));
            }
            if let Some((name, value)) = field.split_once(':') {
                fields.push((name.to_ascii_lowercase(), value.trim().to_owned()));
            }
        }
        if code != 100 {
            break (code, reason, fields);
        }
    };
    let field = |wanted: &str| {
        fields
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value.as_str())
    };
    let location = field("location").map(str::to_owned);
    let mut body = Vec::new();
    let most = http::MAX_RESPONSE_BYTES;
    if head_only || matches!(code, 204 | 304) {
    } else if field("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        loop {
            let size = line(from)?;
            let size = size.split(';').next().unwrap_or_default().trim();
            let size = u64::from_str_radix(size, 16).map_err(|_| unreached("bad chunk"))?;
            if size == 0 {
                break;
            }
            if size > most - body.len() as u64 {
                return Err(SourceError::new("OSError", "response exceeds its bound"));
            }
            if from
                .by_ref()
                .take(size)
                .read_to_end(&mut body)
                .map_err(cut_off)? as u64
                != size
            {
                return Err(SourceError::new("OSError", "the proxy answer was cut off"));
            }
            line(from)?;
        }
    } else {
        let length = field("content-length").and_then(|v| v.parse::<u64>().ok());
        let wanted = length.unwrap_or(most + 1).min(most + 1);
        match from.by_ref().take(wanted).read_to_end(&mut body) {
            // A TLS peer may close with no goodbye after a body of no length.
            Err(error) if length.is_none() && error.kind() == std::io::ErrorKind::UnexpectedEof => {
            }
            other => {
                other.map_err(cut_off)?;
            }
        }
        if length.is_some_and(|length| length <= most && (body.len() as u64) < length) {
            return Err(SourceError::new("OSError", "the proxy answer was cut off"));
        }
    }
    if body.len() as u64 > most {
        return Err(SourceError::new("OSError", "response exceeds its bound"));
    }
    Ok(Answer {
        code,
        reason,
        location,
        body,
    })
}
