//! A careerbrew
//! server on the port that `day/web.json` does not track. Real native servers
//! on free ports over synthetic homes. No Python runs.

mod port_home;

use port_home::{Home, BIN};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TOKEN: &str = "synthetic-serve-token-0123456789";
const OTHER: &str = "a-token-nobody-has-0123456789";

/// A child that is killed when the test ends.
struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A home with a built web app, a stored token and a browser that notes each
/// link. Dropping it stops the server that it tracks.
struct Web {
    home: Home,
    port: u16,
}

fn web(port: u16) -> Web {
    let settings = format!("serve_port: {port}\ntimezone: Etc/UTC\n");
    let token = json!({"token": TOKEN, "created": "2026-11-20T09:00:00+00:00"}).to_string();
    let home = Home::new(&[("settings.yaml", &settings), ("day/web-token.json", &token)]);
    let dist = home.base.join("checkout/web/dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
    let browser = home.base.join("browser");
    fs::write(&browser, "#!/bin/sh\necho \"$1\" >> \"$HOME/links\"\n").unwrap();
    fs::set_permissions(&browser, fs::Permissions::from_mode(0o755)).unwrap();
    Web { home, port }
}

impl Web {
    fn command(&self, args: &[&str]) -> Command {
        let base = &self.home.base;
        let mut command = Command::new(BIN);
        command
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin")
            .env("HOME", base)
            .env("TZ", "UTC")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.home.data),
            )
            .env("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00")
            .env("CAREERBREW_EVENTS", "on")
            .env("CAREERBREW_MODEL_SERVERS", "")
            .env("DO_NOT_TRACK", "1")
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .env("CAREERBREW_NATIVE_REPO", base.join("checkout"))
            .env("BROWSER", base.join("browser"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// `serve` in the foreground, once the port answers.
    fn serve(&self, envs: &[(&str, &str)]) -> Kill {
        let mut command = self.command(&["serve", "--port", &self.port.to_string()]);
        let server = Kill(command.envs(envs.iter().copied()).spawn().unwrap());
        let until = Instant::now() + Duration::from_secs(20);
        while TcpStream::connect(("127.0.0.1", self.port)).is_err() {
            assert!(Instant::now() < until, "the server did not start");
            std::thread::sleep(Duration::from_millis(100));
        }
        server
    }

    /// `open`, within 60 s: its exit code and output.
    fn open(&self) -> (i32, String) {
        let out = self.home.base.join("open.out");
        let file = fs::File::create(&out).unwrap();
        let mut command = self.command(&["open"]);
        command.stdout(file.try_clone().unwrap()).stderr(file);
        let mut open = Kill(command.spawn().unwrap());
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(status) = open.0.try_wait().unwrap() {
                let said = fs::read_to_string(out).unwrap();
                return (status.code().unwrap_or(-1), said);
            }
            assert!(Instant::now() < until, "open did not end");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn links(&self) -> Vec<String> {
        let text = fs::read_to_string(self.home.base.join("links")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    fn tracked(&self) -> Option<u32> {
        let text = fs::read_to_string(self.home.data.join("day/web.json")).ok()?;
        let state: Value = serde_json::from_str(&text).ok()?;
        state["pid"].as_u64().map(|pid| pid as u32)
    }

    fn listeners(&self) -> Vec<u32> {
        let lsof = ["/usr/bin/lsof", "/usr/sbin/lsof"]
            .into_iter()
            .find(|path| std::path::Path::new(path).is_file())
            .expect("lsof is installed");
        let port = format!("-iTCP:{}", self.port);
        let out = Command::new(lsof)
            .args(["-nP", "-t", &port, "-sTCP:LISTEN"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.split_whitespace()
            .map(|p| p.parse().unwrap())
            .collect()
    }

    /// `GET /api/overview`, as the browser tab does.
    fn status(&self, token: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let request = format!(
            "GET /api/overview HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Careerbrew-Token: {token}\r\nConnection: close\r\n\r\n",
            self.port
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut line = String::new();
        BufReader::new(stream.take(4096))
            .read_line(&mut line)
            .unwrap();
        line.split(' ').nth(1).unwrap_or_default().to_owned()
    }

    fn link(&self) -> String {
        format!("http://127.0.0.1:{}/#/today&token={TOKEN}", self.port)
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        let Some(pid) = self.tracked() else { return };
        // Only a careerbrew server, never another process with an old pid.
        let ps = Command::new("/bin/ps")
            .args(["-o", "command=", "-p", &pid.to_string()])
            .output();
        let want = format!("serve --port {}", self.port);
        if ps.is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(&want)) {
            let _ = Command::new("/bin/kill").arg(pid.to_string()).status();
        }
    }
}

fn free_port() -> u16 {
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    held.local_addr().unwrap().port()
}

/// The issue's own case: the old server keeps the port, nothing tracks it.
#[test]
fn open_replaces_an_untracked_server_with_a_link_that_works() {
    let port = free_port();
    let other = web(port);
    let mut old = other.serve(&[]);
    let web = web(port);
    assert_eq!(web.status(TOKEN), "200");

    let (code, said) = web.open();

    assert_eq!(code, 0, "{said}");
    assert!(!said.contains("token="), "{said}");
    assert_eq!(web.links(), [web.link()]);
    let new = web.tracked().expect("a tracked server");
    assert_ne!(new, old.0.id());
    assert!(old.0.try_wait().unwrap().is_some(), "the old server runs");
    assert_eq!(web.listeners(), [new]);
    assert_eq!(web.status(TOKEN), "200", "the old tab keeps working");
    let events = web.home.read("logs/events.jsonl");
    let stops: Vec<Value> = events
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["event"] == "web.untracked")
        .collect();
    assert_eq!(stops.len(), 1, "{events}");
    assert_eq!(
        (&stops[0]["status"], &stops[0]["count"]),
        (&json!("stopped"), &json!(1))
    );
    assert!(!events.contains(TOKEN), "{events}");
}

/// The state names a live pid, but the port answers to another token.
#[test]
fn open_replaces_a_server_with_another_token() {
    let port = free_port();
    let other = web(port);
    let mut old = other.serve(&[("CAREERBREW_SERVE_TOKEN", OTHER)]);
    let web = web(port);
    assert_eq!(web.status(OTHER), "200", "the old server has its own token");
    let state = json!({"pid": std::process::id(), "port": port}).to_string();
    web.home.write("day/web.json", &state);

    let (code, said) = web.open();

    assert_eq!(code, 0, "{said}");
    assert_eq!(web.links(), [web.link()]);
    assert_eq!(
        (web.status(TOKEN), web.status(OTHER)),
        ("200".into(), "401".into())
    );
    assert!(old.0.try_wait().unwrap().is_some(), "the old server runs");
    let new = web.tracked().expect("a replacement pid");
    assert_ne!(new, std::process::id());
    assert_eq!(web.listeners(), [new]);
}

#[test]
fn two_opens_at_once_leave_one_tracked_server() {
    let web = web(free_port());
    let path = web.home.data.join("day/web-token.json");
    fs::remove_file(&path).unwrap();

    let codes = std::thread::scope(|scope| {
        let starts = [(); 2].map(|()| {
            let mut command = web.command(&["open"]);
            scope.spawn(move || {
                let mut open = Kill(command.spawn().unwrap());
                let until = Instant::now() + Duration::from_secs(60);
                loop {
                    if let Some(status) = open.0.try_wait().unwrap() {
                        return status.code();
                    }
                    assert!(Instant::now() < until, "open did not end");
                    std::thread::sleep(Duration::from_millis(50));
                }
            })
        });
        starts.map(|start| start.join().unwrap())
    });

    assert_eq!(codes, [Some(0), Some(0)]);
    let record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let token = record["token"].as_str().unwrap();
    assert!(!token.is_empty());
    let link = format!("http://127.0.0.1:{}/#/today&token={token}", web.port);
    assert_eq!(web.links(), [link.clone(), link]);
    assert_eq!(web.listeners(), [web.tracked().expect("a tracked server")]);
    assert_eq!(web.status(token), "200");
}

#[test]
fn open_never_stops_a_program_that_is_not_careerbrew() {
    let port = free_port();
    let listen = "my $s = IO::Socket::INET->new(LocalAddr => '127.0.0.1', LocalPort => shift, Listen => 5) or die; sleep 120";
    let mut holder = Kill(
        Command::new("/usr/bin/perl")
            .args(["-MIO::Socket::INET", "-e", listen, &port.to_string()])
            .spawn()
            .unwrap(),
    );
    let web = web(port);
    let until = Instant::now() + Duration::from_secs(20);
    while web.listeners() != [holder.0.id()] {
        assert!(Instant::now() < until, "the other program did not listen");
        std::thread::sleep(Duration::from_millis(100));
    }

    let (code, said) = web.open();

    assert_ne!(code, 0, "{said}");
    assert!(said.contains("serve_port"), "{said}");
    assert!(said.contains(&format!("pid {}", holder.0.id())), "{said}");
    assert!(holder.0.try_wait().unwrap().is_none(), "it was stopped");
    let state = match fs::read(web.home.data.join("day/web.json")) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).unwrap(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Value::Null,
        Err(error) => panic!("{error}"),
    };
    assert!(state.is_null() || state == json!({}), "{state}");
    assert_eq!(web.links(), Vec::<String>::new());
}
