//! A small HTTP/1.0 request reader and response writer with the semantics of
//! Python's `BaseHTTPRequestHandler`: one request per connection, headers read
//! as latin-1, the first header of a name wins, and the connection closes after
//! the answer.

use careerbrew_policy::approvals::py_repr;
use std::io::{BufRead, Read, Write};
use std::net::TcpStream;

/// One header line may hold at most this many bytes (Python's `_MAXLINE`).
pub const MAX_LINE: usize = 65_536;
/// At most this many headers (Python's `_MAXHEADERS`).
pub const MAX_HEADERS: usize = 100;

pub struct Request {
    pub method: String,
    /// The raw request target, exactly as the client sent it.
    pub target: String,
    pub headers: Vec<(String, String)>,
    /// An HTTP/0.9 request (`GET /path` with no version): Python answers it
    /// with the body alone, no status line or headers.
    pub http09: bool,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// `urlsplit(target).path`.
    pub fn path(&self) -> &str {
        let t = self.target.as_str();
        let t = t.split_once('#').map_or(t, |(a, _)| a);
        t.split_once('?').map_or(t, |(a, _)| a)
    }
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// One line as `readline(MAX_LINE + 1)` reads it, line end included.
enum Line {
    /// The client sent nothing more (`b""`).
    End,
    /// More than `MAX_LINE` bytes.
    Long,
    Text(Vec<u8>),
}

fn line<R: BufRead>(reader: &mut R) -> std::io::Result<Line> {
    let mut buf = Vec::new();
    let n = reader
        .by_ref()
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(Line::End);
    }
    if buf.len() > MAX_LINE {
        return Ok(Line::Long);
    }
    Ok(Line::Text(buf))
}

/// The explanation Python's `send_error` gives for a 400.
const BAD_REQUEST: &str = "Bad request syntax or unsupported method";

/// Python's `str.split()` whitespace in the latin-1 range.
fn py_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\x0b' | '\x0c' | '\r' | '\x1c'..='\x1f' | ' ' | '\u{85}' | '\u{a0}'
    )
}

/// A request Python refuses before any handler runs, with its `send_error`
/// page (`BaseHTTPRequestHandler`, Python 3.12).
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    /// The status line's reason and the page's message.
    pub message: String,
    pub explain: String,
    /// False when Python had read no request version yet: it then sends the
    /// page alone, with no status line or headers (HTTP/0.9).
    pub head: bool,
    /// True for `HEAD`: Python sends the headers alone.
    pub bodyless: bool,
}

/// `html.escape(text, quote=False)`.
pub(crate) fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Refusal {
    fn new(status: u16, message: impl Into<String>, explain: &str, head: bool) -> Self {
        Self {
            status,
            message: message.into(),
            explain: explain.to_owned(),
            head,
            bodyless: false,
        }
    }

    /// `BaseHTTPRequestHandler` has no `do_` method for this one.
    pub fn unsupported(method: &str) -> Self {
        let message = format!("Unsupported method ({})", py_repr(method));
        let explain = "Server does not support this operation";
        Self {
            bodyless: method == "HEAD",
            ..Self::new(501, message, explain, true)
        }
    }

    /// The bytes Python's `send_error` writes.
    pub fn bytes(&self) -> Vec<u8> {
        let code = self.status;
        let body = format!(
            "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        <p>Error code: {code}</p>\n        <p>Message: {}.</p>\n        <p>Error code explanation: {code} - {}.</p>\n    </body>\n</html>\n",
            html_escape(&self.message),
            html_escape(&self.explain)
        )
        .into_bytes();
        if !self.head {
            return body;
        }
        let mut out = format!("HTTP/1.0 {code} ").into_bytes();
        // The reason is encoded as latin-1, like every char of the request line.
        out.extend(
            self.message
                .chars()
                .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')),
        );
        out.extend_from_slice(
            format!(
                "\r\nServer: careerbrew-web\r\nDate: {}\r\nConnection: close\r\nContent-Type: text/html;charset=utf-8\r\nContent-Length: {}\r\n\r\n",
                http_date(),
                body.len()
            )
            .as_bytes(),
        );
        if !self.bodyless {
            out.extend(body);
        }
        out
    }
}

/// Why a request was not read.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The connection failed or timed out: close it with no answer.
    Closed,
    /// Python answers this request with an error page.
    Refused(Refusal),
}

/// `parse_request` on the request line: the method, the target and whether it
/// is an HTTP/0.9 `GET`. `Ok(None)`: a blank line, which Python closes with no
/// answer.
pub fn parse_request_line(line: &str) -> Result<Option<(String, String, bool)>, Refusal> {
    let words = line
        .split(py_space)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>();
    if words.is_empty() {
        return Ok(None);
    }
    let mut head = false;
    if words.len() >= 3 {
        let version = words[words.len() - 1];
        let bad = || {
            Refusal::new(
                400,
                format!("Bad request version ({})", py_repr(version)),
                BAD_REQUEST,
                false,
            )
        };
        let base = version.strip_prefix("HTTP/").ok_or_else(bad)?;
        let parts = base.split('.').collect::<Vec<_>>();
        let number = |part: &str| {
            (!part.is_empty() && part.len() <= 10 && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse::<u64>().ok())
                .flatten()
        };
        let (Some(major), Some(minor)) = (
            parts.first().and_then(|p| number(p)),
            parts.get(1).and_then(|p| number(p)),
        ) else {
            return Err(bad());
        };
        if parts.len() != 2 {
            return Err(bad());
        }
        if (major, minor) >= (2, 0) {
            return Err(Refusal::new(
                505,
                format!("Invalid HTTP version ({base})"),
                "Cannot fulfill request",
                false,
            ));
        }
        head = true;
    }
    if !(2..=3).contains(&words.len()) {
        return Err(Refusal::new(
            400,
            format!("Bad request syntax ({})", py_repr(line)),
            BAD_REQUEST,
            head,
        ));
    }
    let (method, path) = (words[0], words[1]);
    let http09 = words.len() == 2;
    if http09 && method != "GET" {
        return Err(Refusal::new(
            400,
            format!("Bad HTTP/0.9 request type ({})", py_repr(method)),
            BAD_REQUEST,
            false,
        ));
    }
    // gh-87389: a `//` path start is one `/`, so no client reads it as a host.
    let target = if path.starts_with("//") {
        format!("/{}", path.trim_start_matches('/'))
    } else {
        path.to_owned()
    };
    Ok(Some((method.to_owned(), target, http09)))
}

/// Read the request line and headers as `handle_one_request` does.
/// `Ok(None)`: the client sent nothing, or a blank request line.
pub fn read_request<R: BufRead>(reader: &mut R) -> Result<Option<Request>, ReadError> {
    let first = match line(reader).map_err(|_| ReadError::Closed)? {
        Line::End => return Ok(None),
        Line::Long => {
            // Python clears the version first, so this page has its head.
            return Err(ReadError::Refused(Refusal::new(
                414,
                "Request-URI Too Long",
                "URI is too long",
                true,
            )));
        }
        Line::Text(raw) => latin1(&raw).trim_end_matches(['\r', '\n']).to_owned(),
    };
    let Some((method, target, http09)) = parse_request_line(&first).map_err(ReadError::Refused)?
    else {
        return Ok(None);
    };
    let head = !http09;
    let mut block = Vec::new();
    // `http.client._read_headers`: every line read counts, the blank one too.
    let mut lines = 0;
    loop {
        let raw = match line(reader).map_err(|_| ReadError::Closed)? {
            Line::End => Vec::new(),
            Line::Long => {
                return Err(ReadError::Refused(Refusal::new(
                    431,
                    "Line too long",
                    "got more than 65536 bytes when reading header line",
                    head,
                )));
            }
            Line::Text(raw) => raw,
        };
        lines += 1;
        if lines > MAX_HEADERS {
            return Err(ReadError::Refused(Refusal::new(
                431,
                "Too many headers",
                "got more than 100 headers",
                head,
            )));
        }
        if raw.is_empty() || raw == b"\r\n" || raw == b"\n" {
            break;
        }
        block.extend_from_slice(&raw);
    }
    Ok(Some(Request {
        method,
        target,
        headers: parse_headers(&latin1(&block)),
        http09,
    }))
}

/// Python's `email.feedparser.headerRE`: `From `, a name of printable ASCII
/// but `:` (maybe empty) and a colon, or a leading space or tab.
fn header_like(line: &str) -> bool {
    if line.starts_with("From ") || line.starts_with([' ', '\t']) {
        return true;
    }
    line.find(|c: char| !matches!(c, '!'..='9' | ';'..='~'))
        .is_some_and(|i| line[i..].starts_with(':'))
}

/// `StringIO(newline="").readlines()`: lines end at `\r\n`, `\r` or `\n`,
/// and each keeps its end.
fn split_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let end = match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => Some(i + 2),
            b'\r' | b'\n' => Some(i + 1),
            _ => None,
        };
        if let Some(end) = end {
            lines.push(&text[start..end]);
            start = end;
            i = end;
        } else {
            i += 1;
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// `http.client.parse_headers` on the header lines (latin-1 text): the email
/// feed parser with the `compat32` policy. The first line that is not a
/// header ends the headers; a folded line joins its header, line end kept.
pub fn parse_headers(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = split_lines(text)
        .into_iter()
        .take_while(|l| header_like(l))
        .collect();
    let mut headers = Vec::new();
    // `_parse_headers`: the source lines of the header being read.
    let mut source: Vec<&str> = Vec::new();
    let flush = |source: &mut Vec<&str>, headers: &mut Vec<(String, String)>| {
        let Some((first, rest)) = source.split_first() else {
            return;
        };
        // `header_source_parse`.
        let (name, value) = first.split_once(':').unwrap_or((first, ""));
        let mut value = value.trim_start_matches([' ', '\t']).to_owned();
        value.extend(rest.iter().copied());
        let value = value.trim_end_matches(['\r', '\n']).to_owned();
        headers.push((name.to_owned(), value));
        source.clear();
    };
    for line in lines {
        if line.starts_with([' ', '\t']) {
            // A continuation with no header before it is dropped.
            if !source.is_empty() {
                source.push(line);
            }
            continue;
        }
        flush(&mut source, &mut headers);
        // A `From ` line (Unix envelope) and a line with no name are no header.
        if line.starts_with("From ") || line.starts_with(':') {
            continue;
        }
        source.push(line);
    }
    flush(&mut source, &mut headers);
    headers
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Request Entity Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        _ => "",
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn http_date() -> String {
    chrono::Utc::now()
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string()
}

/// The body of a raw HTTP answer: what Python sends an HTTP/0.9 client.
pub fn body_of(raw: &[u8]) -> &[u8] {
    raw.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map_or(raw, |at| &raw[at + 4..])
}

pub fn write_response(stream: &mut TcpStream, response: &Response) -> std::io::Result<()> {
    let mut out = format!(
        "HTTP/1.0 {} {}\r\nServer: {}\r\nDate: {}\r\n",
        response.status,
        reason(response.status),
        response.header("Server").unwrap_or("careerbrew-web"),
        http_date()
    );
    for (name, value) in &response.headers {
        if name.eq_ignore_ascii_case("Server") {
            continue;
        }
        out.push_str(name);
        out.push_str(": ");
        out.push_str(value);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(&response.body);
    stream.write_all(&bytes)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(raw: &[u8]) -> Result<Option<Request>, ReadError> {
        read_request(&mut std::io::Cursor::new(raw.to_vec()))
    }

    fn refusal(raw: &[u8]) -> Refusal {
        match read(raw) {
            Err(ReadError::Refused(r)) => r,
            Ok(Some(req)) => panic!("read {} {}", req.method, req.target),
            other => panic!("no refusal: {:?}", other.err()),
        }
    }

    fn page(raw: &[u8]) -> String {
        String::from_utf8_lossy(&refusal(raw).bytes()).into_owned()
    }

    #[test]
    fn a_bad_version_gets_pythons_page_without_a_head() {
        let text = page(b"GET / FOO/1.0\r\n\r\n");
        assert!(text.starts_with("<!DOCTYPE HTML>\n"), "{text}");
        assert!(text.contains("<p>Message: Bad request version ('FOO/1.0').</p>"));
        assert!(text.contains(
            "<p>Error code explanation: 400 - Bad request syntax or unsupported method.</p>"
        ));
        for line in [
            "GET / HTTP/1",
            "GET / HTTP/1.x",
            "GET / HTTP/1.0.0",
            "GET / HTTP/12345678901.0",
            "GET / HTTP/.0",
        ] {
            let r = refusal(format!("{line}\r\n\r\n").as_bytes());
            assert_eq!((r.status, r.head), (400, false), "{line}");
            assert!(r.message.starts_with("Bad request version ('"), "{line}");
        }
        assert_eq!(
            refusal(b"GET / HTTP/1.0 <x>\r\n\r\n").message,
            "Bad request version ('<x>')"
        );
        assert!(page(b"GET / HTTP/1.0 <x>\r\n\r\n").contains("version ('&lt;x&gt;')"));
        assert_eq!(
            refusal(b"GET / H'TTP\"/1.0\r\n\r\n").message,
            "Bad request version ('H\\'TTP\"/1.0')"
        );
        // \x85 splits words; \x01 is repr'd.
        assert_eq!(
            refusal(b"GET / HTTP/1.\x85\x01\r\n\r\n").message,
            "Bad request version ('\\x01')"
        );
    }

    #[test]
    fn http2_and_later_get_505_and_four_words_get_a_head() {
        let r = refusal(b"GET / HTTP/2.0\r\n\r\n");
        assert_eq!(
            (r.status, r.message.as_str(), r.head),
            (505, "Invalid HTTP version (2.0)", false)
        );
        assert_eq!(
            refusal(b"GET / HTTP/02.0\r\n\r\n").message,
            "Invalid HTTP version (02.0)"
        );
        let r = refusal(b"A B C HTTP/1.0\r\n\r\n");
        assert_eq!((r.status, r.head), (400, true));
        let bytes = r.bytes();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("HTTP/1.0 400 Bad request syntax ('A B C HTTP/1.0')\r\nServer: careerbrew-web\r\nDate: "), "{text}");
        assert!(text.contains("\r\nConnection: close\r\nContent-Type: text/html;charset=utf-8\r\nContent-Length: 369\r\n\r\n<!DOCTYPE HTML>"));
        let r = refusal(b"GARBAGE\r\n\r\n");
        assert_eq!(
            (r.message.as_str(), r.head),
            ("Bad request syntax ('GARBAGE')", false)
        );
        let r = refusal(b"POST /api/session\r\n\r\n");
        assert_eq!(
            (r.message.as_str(), r.head),
            ("Bad HTTP/0.9 request type ('POST')", false)
        );
    }

    #[test]
    fn python_reads_these_lines_as_requests() {
        let req = read(b"GET\x1c/ HTTP/1.0\r\n\r\n").unwrap().unwrap();
        assert_eq!(
            (req.method.as_str(), req.target.as_str(), req.http09),
            ("GET", "/", false)
        );
        assert_eq!(
            read(b"GET / HTTP/01.0\r\n\r\n").unwrap().unwrap().target,
            "/"
        );
        assert_eq!(
            read(b"GET / HTTP/1.0\xa0\r\n\r\n").unwrap().unwrap().target,
            "/"
        );
        assert_eq!(
            read(b"GET //x//y HTTP/1.0\r\n\r\n")
                .unwrap()
                .unwrap()
                .target,
            "/x//y"
        );
        assert_eq!(read(b"GET / HTTP/1.0").unwrap().unwrap().target, "/");
        let req = read(b"GET /icon.svg\r\nHost: h\r\n\r\n").unwrap().unwrap();
        assert!(req.http09);
        assert_eq!(req.header("Host"), Some("h"));
        // A blank request line closes with no answer.
        assert!(read(b"\r\n").unwrap().is_none());
        assert!(read(b"  \r\n").unwrap().is_none());
        assert!(read(b"").unwrap().is_none());
    }

    #[test]
    fn long_lines_and_header_counts_follow_python() {
        let mut long = b"GET /".to_vec();
        long.extend(std::iter::repeat_n(b'a', 65_540));
        long.extend_from_slice(b" HTTP/1.0\r\n\r\n");
        let r = refusal(&long);
        assert_eq!(
            (r.status, r.message.as_str(), r.head),
            (414, "Request-URI Too Long", true)
        );
        let mut long = b"GET / HTTP/1.0\r\nX: ".to_vec();
        long.extend(std::iter::repeat_n(b'a', 65_540));
        long.extend_from_slice(b"\r\n\r\n");
        let r = refusal(&long);
        assert_eq!(
            (r.status, r.message.as_str(), r.head),
            (431, "Line too long", true)
        );
        let headers = |n: usize, line: &str| {
            let mut raw = format!("{line}\r\n").into_bytes();
            for i in 0..n {
                raw.extend_from_slice(format!("X-{i}: a\r\n").as_bytes());
            }
            raw.extend_from_slice(b"\r\n");
            raw
        };
        assert_eq!(
            read(&headers(99, "GET / HTTP/1.0"))
                .unwrap()
                .unwrap()
                .headers
                .len(),
            99
        );
        let r = refusal(&headers(100, "GET / HTTP/1.0"));
        assert_eq!(
            (r.status, r.message.as_str(), r.explain.as_str(), r.head),
            (431, "Too many headers", "got more than 100 headers", true)
        );
        assert!(!refusal(&headers(100, "GET /")).head);
    }

    #[test]
    fn an_http09_answer_is_the_body_alone() {
        assert_eq!(body_of(b"HTTP/1.0 200 OK\r\nA: b\r\n\r\nbody"), b"body");
        assert_eq!(body_of(b"no head"), b"no head");
    }

    /// Python 3.12.16 truth table: `hex | header list` lines from
    /// `http.client.parse_headers` on the header block.
    const HEADERS_TRUTH: &str = include_str!("../../../tests/fixtures/web/headers-truth.txt");

    fn headers_of(block: &[u8]) -> Vec<(String, String)> {
        let mut raw = b"GET / HTTP/1.0\r\n".to_vec();
        raw.extend_from_slice(block);
        read(&raw).unwrap().unwrap().headers
    }

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn every_header_block_reads_as_python_reads_it() {
        let mut checked = 0;
        for row in HEADERS_TRUTH
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let (input, expected) = row.split_once(" | ").expect("a truth row");
            let expected: Vec<(String, String)> = serde_json::from_str(expected).unwrap();
            assert_eq!(headers_of(&unhex(input)), expected, "input {input}");
            checked += 1;
        }
        assert!(checked >= 40, "only {checked} truth rows");
    }

    #[test]
    fn a_planted_wrong_header_list_fails_the_comparison() {
        // The control: the old reader's answers are not Python's.
        let pair = |n: &str, v: &str| (n.to_owned(), v.to_owned());
        assert_ne!(
            headers_of(b"Junk\r\nHost: h\r\n\r\n"),
            vec![pair("Host", "h")]
        );
        assert_ne!(headers_of(b"X-A: 1\r\n 2\r\n\r\n"), vec![pair("X-A", "1")]);
        assert_ne!(
            headers_of(b"X-A: 1\rHost: h\r\n\r\n"),
            vec![pair("X-A", "1\rHost: h")]
        );
    }
}
