use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

/// The saved token of `fake_web`'s home.
#[allow(dead_code)]
pub const TOKEN: &str =
    "{\n  \"created\": \"2026-11-29T07:00:00+00:00\",\n  \"token\": \"synthetic_token_0123456789abcdef\"\n}";

pub struct Peer {
    pub port: u16,
    child: std::process::Child,
    /// Held open: after 60 seconds libtest prints that the peer still runs,
    /// and a closed pipe would end it.
    _output: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Peer {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    // Keep the recorded setup and answer unchanged. Only the live identity
    // of the synthetic server varies between test processes.
    #[allow(dead_code)]
    pub fn track(&self, root: &std::path::Path, aliases: &mut Vec<(String, &'static str)>) {
        let identity = format!(
            r#""pid": {}, "kind": "native", "build": "fixture-{}""#,
            self.pid(),
            u128::MAX
        );
        for dir in ["snap", "live"] {
            let path = root.join(dir).join("data/day/web.json");
            let state = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, state.replace(r#""pid": 1"#, &identity)).unwrap();
        }
        aliases.insert(0, (identity, r#""pid": 1"#));
    }
}

/// The loopback listener must have its own pid and run serve (#3064).
#[allow(dead_code)]
pub fn fake_web() -> Peer {
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::CommandExt;
    let (_, module) = module_path!().split_once("::").unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg0("web-component")
        .args([
            "serve",
            "--exact",
            "--nocapture",
            &format!("{module}::serve_peer"),
        ])
        .env("STEP_SERVE_PEER", "0")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut peer = Peer {
        port: 0,
        child,
        _output: output,
    };
    peer.port = peer
        ._output
        .by_ref()
        .map_while(Result::ok)
        .find_map(|line| line.strip_prefix("peer-port=")?.parse().ok())
        .expect("loopback fixture did not start");
    peer
}

/// The script lines of a named web server that takes `port` after `secs`.
/// A start sends the token only to the process it launched, so the script
/// becomes the listener (#3064). It writes its pid to `$HOME/pid`.
#[allow(dead_code)]
pub fn server_lines(dir: &std::path::Path, port: u16, secs: u64) -> String {
    let (_, module) = module_path!().split_once("::").unwrap();
    let peer = dir.join("web-component");
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), &peer).unwrap();
    format!(
        "echo $$ > \"$HOME/pid\"\n/bin/sleep {secs}\nexport STEP_SERVE_PEER={port}\nexec \"{}\" serve --exact {module}::serve_peer",
        peer.display()
    )
}

/// Serves on the port in `STEP_SERVE_PEER`; 0 takes a free one.
#[test]
fn serve_peer() {
    let Ok(port) = std::env::var("STEP_SERVE_PEER") else {
        return;
    };
    let port: u16 = port.parse().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    println!("\npeer-port={}", listener.local_addr().unwrap().port());
    for stream in listener.incoming().flatten() {
        let mut stream = stream;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buf = [0u8; 4096];
        let mut n = 0;
        while let Ok(count @ 1..) = stream.read(&mut buf[n..]) {
            n += count;
            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}");
                break;
            }
        }
    }
}
