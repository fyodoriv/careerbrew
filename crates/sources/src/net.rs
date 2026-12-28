//! The real HTTPS GET of the native connector readers (rust-29b): one
//! request through `ureq` (rustls), sorted into the three
//! outcomes a connector reports. Every answer that is not a body or an HTTP
//! error is `Other` with a short category, and that source alone fails.

use std::io::Read;
use std::time::Duration;

/// One GET's outcome.
#[derive(Debug)]
pub enum Got {
    /// A 2xx answer and its whole body (at most `MAX_RESPONSE_BYTES`).
    Body(Vec<u8>),
    /// A 4xx or 5xx answer: its code and its reason phrase, which urllib's
    /// `HTTPError` prints as `HTTP Error <code>: <reason>`.
    Status(u16, String),
    /// A redirect that is not followed, a transport or TLS error, a timeout,
    /// a cut-off body or a body over the bound. The text names the category only: no address,
    /// no header and no token.
    Other(String),
}

const MAX_REDIRECTS: usize = 5;

/// GET `url` with `headers` (name, value). A redirect is followed only on the
/// same scheme, host and port, at most `MAX_REDIRECTS` times, so no header
/// reaches another origin.
pub fn get(url: &str, headers: &[(&str, String)], timeout: Duration) -> Got {
    let mut url = url.to_owned();
    let mut followed = 0;
    loop {
        match send(&url, headers, timeout, None) {
            Sent::Done(got) => return got,
            Sent::Redirect(status, location) => {
                let next = location.and_then(|location| same_origin_target(&url, &location));
                match next {
                    Some(next)
                        if followed < MAX_REDIRECTS && matches!(status, 301..=303 | 307 | 308) =>
                    {
                        url = next;
                        followed += 1;
                    }
                    _ => return not_followed(status),
                }
            }
        }
    }
}

/// The address `location` names, when it has the origin of `from`.
fn same_origin_target(from: &str, location: &str) -> Option<String> {
    let next = url::Url::parse(from).ok()?.join(location).ok()?;
    let plain = next.username().is_empty() && next.password().is_none();
    (plain && crate::http::same_origin(next.as_str(), from)).then(|| next.into())
}

fn not_followed(status: u16) -> Got {
    Got::Other(format!("a redirect was not followed (HTTP {status})"))
}

/// One exchange: an outcome, or a redirect with its status and target.
enum Sent {
    Done(Got),
    Redirect(u16, Option<String>),
}

pub(crate) fn request(
    url: &str,
    headers: &[(&str, String)],
    timeout: Duration,
    body: Option<&str>,
) -> Got {
    match send(url, headers, timeout, body) {
        Sent::Done(got) => got,
        Sent::Redirect(status, _) => not_followed(status),
    }
}

fn send(url: &str, headers: &[(&str, String)], timeout: Duration, body: Option<&str>) -> Sent {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(timeout)
        .build();
    let mut request = if body.is_some() {
        agent.post(url)
    } else {
        agent.get(url)
    };
    for (name, value) in headers {
        request = request.set(name, value);
    }
    let response = match match body {
        Some(text) => request.send_string(text),
        None => request.call(),
    } {
        Ok(response) => response,
        Err(ureq::Error::Status(code, response)) => {
            // `http.client` strips the reason phrase.
            return Sent::Done(Got::Status(code, response.status_text().trim().to_owned()));
        }
        Err(error) => return Sent::Done(Got::Other(transport_reason(&error).to_owned())),
    };
    let status = response.status();
    if (300..400).contains(&status) {
        let location = response.header("location").map(str::to_owned);
        return Sent::Redirect(status, location);
    }
    if !(200..300).contains(&status) {
        return Sent::Done(Got::Other(format!("an unexpected answer (HTTP {status})")));
    }
    let limit = crate::http::MAX_RESPONSE_BYTES;
    let mut body = Vec::new();
    Sent::Done(
        match response
            .into_reader()
            .take(limit + 1)
            .read_to_end(&mut body)
        {
            Ok(_) if body.len() as u64 <= limit => Got::Body(body),
            Ok(_) => Got::Other("the answer is too large".to_owned()),
            Err(error) if timed_out(&error) => Got::Other("timed out".to_owned()),
            Err(_) => Got::Other("the answer was cut off".to_owned()),
        },
    )
}

fn timed_out(error: &(dyn std::error::Error + 'static)) -> bool {
    let io = error.downcast_ref::<std::io::Error>();
    io.is_some_and(|io| io.kind() == std::io::ErrorKind::TimedOut)
        || error.source().is_some_and(timed_out)
}

fn transport_reason(error: &ureq::Error) -> &'static str {
    match error.kind() {
        _ if timed_out(error) => "timed out",
        ureq::ErrorKind::Dns => "the host name did not resolve",
        ureq::ErrorKind::ConnectionFailed => "could not connect",
        _ => "the connection failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// A redirect can name a host the plugin policy does not allow (#2133),
    /// so this client follows none to another origin and no header reaches it.
    #[test]
    fn a_redirect_is_not_followed() {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let source = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", source.local_addr().unwrap());
        let location = format!("http://{}/", target.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = source.accept().unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
        });
        let headers = [("Authorization", "Bearer synthetic".to_owned())];
        let got = get(&url, &headers, Duration::from_secs(10));
        server.join().unwrap();
        assert!(
            matches!(&got, Got::Other(why) if why == "a redirect was not followed (HTTP 302)"),
            "{got:?}"
        );
        assert_eq!(
            target.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
