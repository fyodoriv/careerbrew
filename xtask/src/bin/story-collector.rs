//! The stand-in collector of the telemetry story (US-282), without Python
//! (#2246). `tests/e2e/us-282-telemetry-sink.sh` builds it and runs it.
//!
//! `story-collector <folder>` listens on a free port and writes it to
//! `<folder>/port`. `POST /batch/` is appended to `posthog`. Every other POST
//! is a HEC batch: it needs the token of `CB_TEST_HEC_TOKEN`, goes to
//! `received` as one line, and is answered as `<folder>/reply` says (`hec`,
//! `http`, `redirect`, `hold`). A redirect leads to a second port whose first
//! hit leaves `redirect-hit`.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let Some(root) = std::env::args().nth(1) else {
        eprintln!("usage: story-collector <folder>");
        return ExitCode::from(2);
    };
    let token = std::env::var("CB_TEST_HEC_TOKEN").unwrap_or_default();
    match serve(Path::new(&root), &token) {
        Ok(()) => ExitCode::SUCCESS,
        Err(fault) => {
            eprintln!("story-collector: {fault}");
            ExitCode::from(2)
        }
    }
}

struct Request {
    path: String,
    authorization: String,
    body: String,
}

fn request(stream: &TcpStream) -> std::io::Result<Request> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
    let mut authorization = String::new();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("authorization") {
                value.trim().clone_into(&mut authorization);
            }
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Request {
        path,
        authorization,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

fn answer(mut stream: &TcpStream, status: &str, headers: &str, body: &str) -> std::io::Result<()> {
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
}

fn append(path: &Path, line: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(format!("{line}\n").as_bytes())
}

fn collect(stream: &TcpStream, root: &Path, token: &str, target: u16) -> std::io::Result<()> {
    let got = request(stream)?;
    if got.path == "/batch/" {
        append(&root.join("posthog"), &got.body)?;
        return answer(stream, "200 OK", "", "");
    }
    // A wrong token gets no answer at all.
    if got.authorization != format!("Splunk {token}") {
        return Ok(());
    }
    let events: Option<Vec<Value>> = got
        .body
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line)
                .ok()?
                .get("event")
                .cloned()
        })
        .collect();
    let Some(events) = events else {
        return Err(std::io::Error::other(
            "a batch line is not JSON with an event",
        ));
    };
    let row = json!({"path": got.path, "events": events, "body": got.body});
    append(&root.join("received"), &row.to_string())?;
    let reply = std::fs::read_to_string(root.join("reply")).unwrap_or_default();
    let reply = reply.trim();
    if reply == "hold" {
        std::fs::write(root.join("held"), "")?;
        for _ in 0..200 {
            if root.join("release").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    if reply == "redirect" {
        let location = format!("Location: http://127.0.0.1:{target}/target\r\n");
        return answer(stream, "302 Found", &location, "");
    }
    let code = if reply == "hec" && events.first().is_some_and(|event| event["count"] == 501) {
        6
    } else {
        0
    };
    // The reason and the body carry the token: no message may repeat them.
    let status = if reply == "http" {
        format!("403 {token}")
    } else {
        "200 OK".to_owned()
    };
    answer(
        stream,
        &status,
        "",
        &json!({"code": code, "text": token}).to_string(),
    )
}

fn serve(root: &Path, token: &str) -> std::io::Result<()> {
    let target = TcpListener::bind("127.0.0.1:0")?;
    let target_port = target.local_addr()?.port();
    let hit = root.join("redirect-hit");
    std::thread::spawn(move || {
        for stream in target.incoming().flatten() {
            let _ = std::fs::write(&hit, "");
            let _ = request(&stream).and_then(|_| answer(&stream, "200 OK", "", ""));
        }
    });
    let collector = TcpListener::bind("127.0.0.1:0")?;
    let port = collector.local_addr()?.port();
    std::fs::write(root.join("port.new"), port.to_string())?;
    std::fs::rename(root.join("port.new"), root.join("port"))?;
    for stream in collector.incoming() {
        let stream = stream?;
        let (root, token) = (root.to_path_buf(), token.to_owned());
        std::thread::spawn(move || {
            if let Err(fault) = collect(&stream, &root, &token, target_port) {
                eprintln!("story-collector: {fault}");
            }
        });
    }
    Ok(())
}
