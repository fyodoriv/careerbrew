//! One GET the way `http.client` sends it, for what `ureq` cannot send
//! (#2327): a TLS proxy for a plain request, an address that holds a user
//! name, and an address `ureq` would change on the way.

use crate::{http, Result, SourceError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where one request goes.
pub(crate) struct Route {
    /// `host:port` of the peer: the proxy, or the address's own host.
    pub server: String,
    /// The peer speaks TLS.
    pub tls: bool,
    /// `user:password` of the proxy.
    pub login: Option<String>,
    /// The peer is the address's own host: the request line holds the path.
    pub direct: bool,
    /// `host:port` to tunnel to through the proxy, for an `https://` address.
    pub tunnel: Option<String>,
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
    secure(socket, &route.server)
}

/// TLS over `stream`, with the certificate checked for the host of `server`.
fn secure(stream: impl Read + Write + 'static, server: &str) -> Result<Box<dyn Stream>> {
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
    let host = server.rsplit_once(':').map_or("", |(host, _)| host);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let name = rustls::pki_types::ServerName::try_from(certified(host)).map_err(unreached)?;
    let session = rustls::ClientConnection::new(Arc::new(config), name).map_err(unreached)?;
    Ok(Box::new(rustls::StreamOwned::new(session, stream)))
}

/// GET `url`, as written, by `route`. An `https://` address with a user name
/// is only asked for its tunnel: `urllib` puts the name in the host it then
/// checks the certificate against, so no answer of it is ever read.
pub(crate) fn get(
    route: &Route,
    url: &str,
    headers: &[(&str, String)],
    deadline: Option<Instant>,
) -> Result<Answer> {
    exchange(route, url, headers, deadline).map_err(|mut error| {
        // A direct request has no proxy to name.
        if route.direct {
            error.message = error.message.replace("the proxy ", "the server ");
        }
        error
    })
}

fn exchange(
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
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A direct request has no fragment; a proxy gets it.
    let path = rest[netloc.len()..].split('#').next().unwrap_or_default();
    let slash = if path.starts_with('/') { "" } else { "/" };
    let target = if route.direct || route.tunnel.is_some() {
        format!("{slash}{path}")
    } else {
        url.to_owned()
    };
    // What `http.client` refuses to put in a request line.
    if target.chars().any(|c| c <= ' ' || c == '\u{7f}') {
        return Err(SourceError::new(
            "InvalidURL",
            "the address cannot be requested",
        ));
    }
    if !target.is_ascii() {
        return Err(SourceError::new(
            "UnicodeEncodeError",
            "the address is not ASCII",
        ));
    }
    let https = scheme.eq_ignore_ascii_case("https");
    let signs_in = route.login.as_ref().map(|login| {
        use base64::Engine as _;
        let coded = base64::engine::general_purpose::STANDARD.encode(login);
        format!("Proxy-Authorization: Basic {coded}\r\n")
    });
    let end = Instant::now() + limit;
    let mut stream = connect(route, end)?;
    if https && !route.direct {
        let name = route.tunnel.as_deref().unwrap_or(netloc);
        let host = name.rsplit_once('@').map_or(name, |(_, host)| host);
        let port = if host.rfind(':') > host.rfind(']') {
            ""
        } else {
            ":443"
        };
        let login = signs_in.as_deref().unwrap_or_default();
        let ask = format!("CONNECT {name}{port} HTTP/1.1\r\nHost: {name}{port}\r\n{login}\r\n");
        send(&mut stream, &ask)?;
        // Nothing follows the answer until this side speaks again.
        let mut answer = BufReader::new(stream);
        let code = read(&mut answer, true)?.code;
        if route.tunnel.is_none() || code != 200 {
            return Err(unreached(format!("tunnel {code}")));
        }
        stream = secure(answer.into_inner(), &format!("{name}{port}"))?;
    }
    let mut head = format!("GET {target} HTTP/1.1\r\nHost: {netloc}\r\n");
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
    // A tunnel already took the proxy's password.
    if route.tunnel.is_none() {
        head.push_str(signs_in.as_deref().unwrap_or_default());
    }
    head.push_str("\r\n");
    send(&mut stream, &head)?;
    read(&mut BufReader::new(stream), false)
}

fn send(stream: &mut Box<dyn Stream>, text: &str) -> Result<()> {
    stream.write_all(text.as_bytes()).map_err(unreached)?;
    stream.flush().map_err(unreached)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direct_request_names_the_server() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let route = Route {
            server: server.local_addr().unwrap().to_string(),
            tls: false,
            login: None,
            direct: true,
            tunnel: None,
        };
        std::thread::spawn(move || drop(server.accept()));
        let error = get(&route, "http://pages.example.net/", &[], None)
            .err()
            .unwrap();
        assert!(error.message.contains("the server "), "{}", error.message);
        assert!(!error.message.contains("proxy"), "{}", error.message);
    }

    #[test]
    fn an_ipv6_alias_is_certified_by_its_address() {
        let alias = format!("{:032x}.ipv6.invalid", 0xfe80_u128 << 112 | 1);
        assert_eq!(certified(&alias), "fe80::1");
        let zoned = format!("{:032x}z656e30.ipv6.invalid", 1);
        assert_eq!(certified(&zoned), "::1");
        for plain in ["proxy.example.net", "127.0.0.1", "short.ipv6.invalid"] {
            assert_eq!(certified(plain), plain);
        }
    }

    /// Each read is quick, so only a deadline for the whole request ends this.
    #[test]
    fn an_endless_100_answer_ends_at_the_deadline() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let route = Route {
            server: server.local_addr().unwrap().to_string(),
            tls: false,
            login: None,
            direct: false,
            tunnel: None,
        };
        std::thread::spawn(move || {
            let (mut link, _) = server.accept().unwrap();
            while link.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let started = Instant::now();
        let got = get(
            &route,
            "http://pages.example.net/",
            &[],
            Some(started + Duration::from_millis(400)),
        );
        assert_eq!(got.err().map(|error| error.class), Some("URLError"));
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
