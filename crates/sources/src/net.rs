//! The real HTTPS GET of the native connector readers (rust-29b): one
//! request through `ureq` (rustls, no redirects), sorted into the three
//! outcomes Python's `connectors.http_json` can turn into the same result.
//! Every other answer is `Other`, and the caller hands the run to Python.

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
    /// A redirect, a transport or TLS error, a timeout or a body over the
    /// bound: urllib would follow, or fail with a text this port does not
    /// spell, so the caller refuses.
    Other,
}

/// GET `url` with `headers` (name, value). Redirects are not followed.
pub fn get(url: &str, headers: &[(&str, String)], timeout: Duration) -> Got {
    request(url, headers, timeout, None)
}

pub(crate) fn request(
    url: &str,
    headers: &[(&str, String)],
    timeout: Duration,
    body: Option<&str>,
) -> Got {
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
            return Got::Status(code, response.status_text().trim().to_owned());
        }
        Err(_) => return Got::Other,
    };
    if !(200..300).contains(&response.status()) {
        return Got::Other;
    }
    let limit = crate::http::MAX_RESPONSE_BYTES;
    let mut body = Vec::new();
    match response
        .into_reader()
        .take(limit + 1)
        .read_to_end(&mut body)
    {
        Ok(_) if body.len() as u64 <= limit => Got::Body(body),
        _ => Got::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// A redirect can name a host the plugin policy does not allow (#2133),
    /// so this client follows none and no header reaches the target.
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
        assert!(matches!(got, Got::Other), "{got:?}");
        assert_eq!(
            target.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
