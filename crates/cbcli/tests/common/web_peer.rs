use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

/// The saved token of `fake_web`'s home.
pub const TOKEN: &str =
    "{\n  \"created\": \"2026-11-29T07:00:00+00:00\",\n  \"token\": \"synthetic_token_0123456789abcdef\"\n}";

/// A stand-in for a running careerbrew web app: every request gets
/// `200 {"ok": true}`, which is all `server._ping` checks.
pub fn fake_web() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                let body = b"{\"ok\": true}";
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            });
        }
    });
    port
}
