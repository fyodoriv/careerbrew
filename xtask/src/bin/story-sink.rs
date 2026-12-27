//! A loopback endpoint for stories, without Python (#2246).
//!
//! `story-sink <port-file> <bodies-file>` listens on a free port, writes the
//! port to the first file, appends each request body and a newline to the
//! second, and answers 200. The story owns the process and ends it.

use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [port, bodies] = args.as_slice() else {
        return Err(io::Error::other(
            "usage: story-sink <port-file> <bodies-file>",
        ));
    };
    let listener = TcpListener::bind("127.0.0.1:0")?;
    std::fs::write(port, listener.local_addr()?.port().to_string())?;
    for stream in listener.incoming() {
        // A client that gives up must not end the endpoint.
        let _ = answer(stream?, Path::new(bodies));
    }
    Ok(())
}

fn answer(stream: TcpStream, bodies: &Path) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().map_err(io::Error::other)?;
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    body.push(b'\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(bodies)?
        .write_all(&body)?;
    reader
        .into_inner()
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}
