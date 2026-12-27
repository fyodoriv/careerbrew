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
    /// Credentials for the TLS proxy inside the CONNECT tunnel only.
    pub forwarded_login: Option<String>,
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

fn connect(server: &str, tls: bool, end: Instant) -> Result<Box<dyn Stream>> {
    let limit = left(end).map_err(unreached)?;
    let addresses = crate::transport::resolve(server).map_err(unreached)?;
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
    if !tls {
        return Ok(Box::new(socket));
    }
    secure(socket, server)
}

/// The system's trust roots, as `ureq` and Python's `ssl` take them.
fn trust() -> std::result::Result<rustls::ClientConfig, rustls::Error> {
    let mut roots = rustls::RootCertStore::empty();
    for certificate in rustls_native_certs::load_native_certs().unwrap_or_default() {
        // A root this library cannot read is left out.
        let _ = roots.add(certificate);
    }
    Ok(rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth())
}

/// The TLS of a `ureq` request through a proxy. `ureq` writes the whole
/// address in the request line inside the tunnel too; the server at its end
/// gets the path only, as `urllib` sends it.
pub(crate) struct TunnelTls(Arc<rustls::ClientConfig>);

impl TunnelTls {
    /// The trust roots are read once for each process, as `ureq` does for its
    /// own TLS. They live until the process ends.
    pub(crate) fn shared() -> std::result::Result<Arc<Self>, rustls::Error> {
        static TLS: std::sync::OnceLock<std::result::Result<Arc<TunnelTls>, rustls::Error>> =
            std::sync::OnceLock::new();
        TLS.get_or_init(|| Ok(Arc::new(TunnelTls(Arc::new(trust()?)))))
            .clone()
    }
}

impl ureq::TlsConnector for TunnelTls {
    fn connect(
        &self,
        name: &str,
        io: Box<dyn ureq::ReadWrite>,
    ) -> std::result::Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        Ok(Box::new(TunnelEnd {
            stream: self.0.connect(name, io)?,
            started: false,
        }))
    }
}

#[derive(Debug)]
struct TunnelEnd {
    stream: Box<dyn ureq::ReadWrite>,
    started: bool,
}

/// The request line `METHOD https://host/path ...` as its two parts around
/// `https://host`. `ureq` writes the line and the headers in one call.
fn around_origin(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let method = line.iter().position(|byte| *byte == b' ')? + 1;
    let rest = line[method..].strip_prefix(b"https://")?;
    let path = rest.iter().position(|byte| *byte == b'/')?;
    Some((&line[..method], &rest[path..]))
}

impl Read for TunnelEnd {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.stream.read(into)
    }
}

impl Write for TunnelEnd {
    fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
        if !std::mem::replace(&mut self.started, true) {
            if let Some((method, path)) = around_origin(from) {
                self.stream.write_all(&[method, path].concat())?;
                return Ok(from.len());
            }
        }
        self.stream.write(from)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

impl ureq::ReadWrite for TunnelEnd {
    fn socket(&self) -> Option<&TcpStream> {
        self.stream.socket()
    }
}

/// TLS over `stream`, with the certificate checked for the host of `server`.
fn secure(stream: impl Read + Write + 'static, server: &str) -> Result<Box<dyn Stream>> {
    let config = trust().map_err(unreached)?;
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
    let path = crate::transport::before_fragment(&rest[netloc.len()..]);
    let slash = if path.starts_with('/') { "" } else { "/" };
    let https = scheme.eq_ignore_ascii_case("https");
    // `urllib` decodes the codes of a host before it uses it.
    let odd = crate::transport::decodes_host(url);
    let host = if odd {
        crate::transport::unquoted(netloc)
    } else {
        netloc.to_owned()
    };
    // The peer an odd host names: the server itself, or the tunnel's end.
    let peer = if odd && (route.direct || (https && route.tunnel.is_some())) {
        let controls = if route.direct {
            "InvalidURL"
        } else {
            "ValueError"
        };
        let default = if https { 443 } else { 80 };
        Some(crate::odd_host::peer(&host, controls, default)?)
    } else {
        None
    };
    let target = if route.direct || (https && route.tunnel.is_some()) {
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
    let encoded = |(name, port): &(String, String)| {
        crate::odd_host::idna(name).map(|name| format!("{name}:{port}"))
    };
    // A tunnel takes the IDNA name before the `Host` line exists. A direct
    // request writes the line first.
    let early = match &peer {
        Some(peer) if !route.direct => Some(encoded(peer)?),
        _ => None,
    };
    let host_line = if odd {
        crate::odd_host::line(&host)?
    } else {
        host.into_bytes()
    };
    let peer = match early {
        Some(name) => Some(name),
        None => peer.as_ref().map(encoded).transpose()?,
    };
    let authorization = |login: &String| {
        use base64::Engine as _;
        let coded = base64::engine::general_purpose::STANDARD.encode(login);
        format!("Proxy-Authorization: Basic {coded}\r\n")
    };
    let signs_in = route.login.as_ref().map(authorization);
    let end = Instant::now() + limit;
    let server = match &peer {
        Some(peer) if route.direct => peer,
        _ => &route.server,
    };
    let mut stream = connect(server, route.tls, end)?;
    if (https && !route.direct) || route.tunnel.is_some() {
        let name = peer
            .as_deref()
            .or(route.tunnel.as_deref())
            .unwrap_or(netloc);
        let name = name.strip_suffix(':').unwrap_or(name);
        let host = name.rsplit_once('@').map_or(name, |(_, host)| host);
        let port = if host.rfind(':') > host.rfind(']') {
            ""
        } else {
            ":443"
        };
        let login = signs_in.as_deref().unwrap_or_default();
        let ask = format!("CONNECT {name}{port} HTTP/1.1\r\nHost: {name}{port}\r\n{login}\r\n");
        send(&mut stream, ask.as_bytes())?;
        // Nothing follows the answer until this side speaks again.
        let mut answer = BufReader::new(stream);
        let code = read(&mut answer, true)?.code;
        if route.tunnel.is_none() || code != 200 {
            return Err(unreached(format!("tunnel {code}")));
        }
        stream = secure(answer.into_inner(), &format!("{name}{port}"))?;
    }
    let mut head = b"\r\nAccept-Encoding: identity\r\nConnection: close\r\n".to_vec();
    if !headers.iter().any(|(name, _)| *name == "User-Agent") {
        head.extend(b"User-Agent: careerbrew\r\n");
    }
    for (name, value) in headers {
        head.extend(format!("{name}: ").into_bytes());
        head.extend(crate::odd_host::line(value)?);
        head.extend(b"\r\n");
    }
    // A tunnel already took the proxy's password.
    if route.tunnel.is_none() {
        head.extend(signs_in.as_deref().unwrap_or_default().bytes());
    } else if let Some(login) = &route.forwarded_login {
        head.extend(authorization(login).bytes());
    }
    head.extend(b"\r\n");
    // The `Host` line is Latin-1, not UTF-8.
    let mut wire = format!("GET {target} HTTP/1.1\r\nHost: ").into_bytes();
    wire.extend(host_line);
    wire.extend(head);
    send(&mut stream, &wire)?;
    read(&mut BufReader::new(stream), false)
}

/// The parts of an address, as `urllib.parse.urlparse` cuts them.
struct Parts {
    scheme: String,
    netloc: String,
    path: String,
    params: String,
    query: String,
    fragment: String,
}

fn parts(url: &str) -> Parts {
    let url = url
        .trim_start_matches(|c| c <= ' ')
        .replace(['\t', '\r', '\n'], "");
    let mut rest = url.as_str();
    let mut scheme = String::new();
    if let Some((name, after)) = rest.split_once(':') {
        if name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        {
            scheme = name.to_ascii_lowercase();
            rest = after;
        }
    }
    let mut netloc = "";
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        (netloc, rest) = after.split_at(end);
    }
    let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let (mut path, query) = rest.split_once('?').unwrap_or((rest, ""));
    // Only the last segment has parameters.
    let last = path.rfind('/').unwrap_or(0);
    let mut params = "";
    if let Some(at) = path[last..].find(';') {
        (path, params) = (&path[..last + at], &path[last + at + 1..]);
    }
    Parts {
        scheme,
        netloc: netloc.to_owned(),
        path: path.to_owned(),
        params: params.to_owned(),
        query: query.to_owned(),
        fragment: fragment.to_owned(),
    }
}

/// `urllib.parse.urlunparse`: an empty query or fragment is left out.
fn unparse(of: &Parts) -> String {
    let mut url = of.path.clone();
    if !of.params.is_empty() {
        url = format!("{url};{}", of.params);
    }
    if !of.netloc.is_empty() || (!of.scheme.is_empty() && !url.starts_with("//")) {
        if !url.is_empty() && !url.starts_with('/') {
            url.insert(0, '/');
        }
        url = format!("//{}{url}", of.netloc);
    }
    if !of.scheme.is_empty() {
        url = format!("{}:{url}", of.scheme);
    }
    for (mark, text) in [('?', &of.query), ('#', &of.fragment)] {
        if !text.is_empty() {
            url.push(mark);
            url.push_str(text);
        }
    }
    url
}

/// `urllib.parse.urljoin`.
fn join(base: &str, url: &str) -> String {
    if url.is_empty() {
        return base.to_owned();
    }
    let from = parts(base);
    let mut to = parts(url);
    if to.scheme.is_empty() {
        to.scheme.clone_from(&from.scheme);
    }
    if to.scheme != from.scheme || !matches!(to.scheme.as_str(), "http" | "https" | "ftp") {
        return url.to_owned();
    }
    if !to.netloc.is_empty() {
        return unparse(&to);
    }
    to.netloc = from.netloc;
    if to.path.is_empty() && to.params.is_empty() {
        to.path = from.path;
        to.params = from.params;
        if to.query.is_empty() {
            to.query = from.query;
        }
        return unparse(&to);
    }
    let relative = !to.path.starts_with('/');
    let mut segments: Vec<&str> = Vec::new();
    if relative {
        segments = from.path.split('/').collect();
        if segments.last() != Some(&"") {
            segments.pop();
        }
    }
    segments.extend(to.path.split('/'));
    let end = segments.len() - 1;
    let mut resolved = Vec::new();
    for (at, segment) in segments.iter().enumerate() {
        match *segment {
            // A relative path drops its empty inner segments; a path from
            // the root keeps them.
            "" if relative && at > 0 && at < end => {}
            ".." => {
                resolved.pop();
            }
            "." => {}
            other => resolved.push(other),
        }
    }
    if matches!(segments[end], "." | "..") {
        resolved.push("");
    }
    let path = resolved.join("/");
    to.path = if path.is_empty() { "/".into() } else { path };
    unparse(&to)
}

/// The address a redirect to `location` leads to, as `urllib`'s redirect
/// handler builds it. None for a scheme that it does not follow.
/// `location` holds one character for each byte of the header.
pub(crate) fn redirected(base: &str, location: &str) -> Option<String> {
    let mut to = parts(location);
    if !matches!(to.scheme.as_str(), "http" | "https" | "ftp" | "") {
        return None;
    }
    if to.path.is_empty() && !to.netloc.is_empty() {
        to.path = "/".into();
    }
    // `quote` with every punctuation mark safe.
    let quoted: String = unparse(&to)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c.is_ascii_punctuation() {
                c.to_string()
            } else {
                format!("%{:02X}", u32::from(c))
            }
        })
        .collect();
    Some(join(base, &quoted))
}

fn send(stream: &mut Box<dyn Stream>, bytes: &[u8]) -> Result<()> {
    stream.write_all(bytes).map_err(unreached)?;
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
    while matches!(bytes.last(), Some(b'\r' | b'\n')) {
        bytes.pop();
    }
    Ok(bytes.into_iter().map(char::from).collect())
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
                // `http.client` keeps the blanks at the end of a value.
                let value = value.trim_start_matches([' ', '\t']);
                fields.push((name.to_ascii_lowercase(), value.to_owned()));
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
    // The caller uses only the status and Location of a non-success reply.
    // A truncated body must not erase either one.
    if head_only || code == 204 || !(200..300).contains(&code) {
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
        let length = field("content-length").and_then(|v| v.trim_end().parse::<u64>().ok());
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
    fn a_truncated_redirect_body_keeps_the_status_and_location() {
        let mut input =
            &b"HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 8\r\n\r\ncut"[..];
        let answer = read(&mut input, false).unwrap();
        assert_eq!(answer.code, 302);
        assert_eq!(answer.location.as_deref(), Some("/next"));
    }

    #[test]
    fn a_direct_request_names_the_server() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let route = Route {
            server: server.local_addr().unwrap().to_string(),
            tls: false,
            login: None,
            direct: true,
            tunnel: None,
            forwarded_login: None,
        };
        std::thread::spawn(move || drop(server.accept()));
        let error = get(&route, "http://pages.example.net/", &[], None)
            .err()
            .unwrap();
        assert!(error.message.contains("the server "), "{}", error.message);
        assert!(!error.message.contains("proxy"), "{}", error.message);
    }

    /// The answers of Python 3.12, recorded on hosted run 51940550086.
    #[test]
    fn a_redirect_leads_where_urllib_goes() {
        let deep = "http://h.example/a/b/c?q=1#f";
        let bare = "http://h.example";
        for (location, from_deep, from_bare) in [
            ("/{next}", "http://h.example/{next}", "/{next}"),
            ("{n}", "http://h.example/a/b/{n}", "/{n}"),
            ("/x ", "http://h.example/x%20", "/x%20"),
            ("../x/./y", "http://h.example/a/x/y", "/x/y"),
            ("/a/../b/.", "http://h.example/b/", "/b/"),
            ("a//b//", "http://h.example/a/b/a/b/", "/a/b/"),
            ("//other.example/{x}", "http://other.example/{x}", ""),
            ("http://other.example?z=1", "http://other.example/?z=1", ""),
            (
                "HTTP://Other.example/a/../{y} z",
                "http://Other.example/a/../{y}%20z",
                "",
            ),
            ("?z={1}", "http://h.example/a/b/c?z={1}", "?z={1}"),
            ("?", deep, bare),
            ("#frag", "http://h.example/a/b/c?q=1#frag", "#frag"),
            ("", deep, bare),
            ("..", "http://h.example/a/", "/"),
            ("../../../../z", "http://h.example/z", "/z"),
            (";p", "http://h.example/a/b/;p", "/;p"),
            ("x;p?q=2#g", "http://h.example/a/b/x;p?q=2#g", "/x;p?q=2#g"),
            ("/x?#", "http://h.example/x", "/x"),
            ("/\u{c3}\u{a9}", "http://h.example/%C3%A9", "/%C3%A9"),
            ("\\back", "http://h.example/a/b/\\back", "/\\back"),
            (
                "%2e%2e/%7B",
                "http://h.example/a/b/%2e%2e/%7B",
                "/%2e%2e/%7B",
            ),
            ("http:rel", "http://h.example/rel", "/rel"),
            ("https:/x", "https:///x", ""),
            ("/a\tb", "http://h.example/ab", "/ab"),
            ("/p//q", "http://h.example/p//q", "/p//q"),
        ] {
            assert_eq!(redirected(deep, location).unwrap(), from_deep, "{location}");
            // An empty third column: the same answer from both addresses.
            let want = match from_bare {
                "" => from_deep.to_owned(),
                full if full.starts_with("http") => full.to_owned(),
                tail => format!("{bare}{tail}"),
            };
            assert_eq!(redirected(bare, location).unwrap(), want, "{location}");
        }
        assert_eq!(redirected(deep, "x:y"), None);
    }

    #[test]
    fn an_ipv6_alias_is_certified_by_its_address() {
        let alias = format!("{:032x}.ipv6.invalid", 0x2001_0db8_u128 << 96 | 1);
        assert_eq!(certified(&alias), "2001:db8::1");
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
            forwarded_login: None,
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
