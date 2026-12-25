//! The server start cases of `tests/unit/test_slow_start.py` (#2088), with no
//! Python. A shell script stands for the server, so no web build is needed.
mod port_home;
use port_home::Home;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const NOW: &str = "2026-11-20T09:00:00+00:00";

fn free_port() -> u16 {
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    held.local_addr().unwrap().port()
}

fn script(home: &Home, name: &str, body: &str) -> String {
    let path = home.base.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_str().unwrap().to_owned()
}

/// `careerbrew open` with `server` as the web server: its answer and wait.
fn open(home: &Home, server: &str) -> (i32, String, Duration) {
    let dist = home.base.join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("index.html"), "").unwrap();
    for opener in ["open", "xdg-open"] {
        script(home, opener, "echo \"$@\" >> \"$HOME/opened\"");
    }
    let server = script(home, "server", server);
    let path = format!("{}:/usr/bin:/bin:/usr/sbin", home.base.display());
    let start = Instant::now();
    let (code, out, _) = home.run_with(
        NOW,
        &[
            ("PATH", &path),
            ("CAREERBREW_WEB_BIN", &server),
            ("CAREERBREW_WEB_DIST", dist.to_str().unwrap()),
            // The server command names an interpreter; this one never runs.
            ("CAREERBREW_NATIVE_PYTHON", "/bin/sh"),
        ],
        &["open"],
    );
    (code, out, start.elapsed())
}

fn home(port: u16) -> Home {
    let settings = format!("serve_port: {port}\nrun_pages: false\n");
    Home::new(&[("settings.yaml", &settings)])
}

#[test]
fn a_server_that_answers_late_is_used() {
    let port = free_port();
    let home = home(port);
    let pid = home.base.join("pid");
    let seen = pid.clone();
    // The server takes its port after 8 s, past the old 5 s wait.
    std::thread::spawn(move || {
        while !seen.is_file() {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_secs(8));
        let held = TcpListener::bind(("127.0.0.1", port)).unwrap();
        for stream in held.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0u8; 4096]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ok\": true}");
        }
    });
    let (code, out, _) = open(&home, "echo $$ > \"$HOME/pid\"\nexec /bin/sleep 40");
    assert_eq!(code, 0, "{out}");
    let opened = std::fs::read_to_string(home.base.join("opened")).unwrap();
    let want = format!("http://127.0.0.1:{port}/#");
    assert!(
        opened.starts_with(&want) && opened.contains("token="),
        "{opened}"
    );
    let pid = std::fs::read_to_string(pid).unwrap();
    let stop = std::process::Command::new("/bin/kill")
        .arg(pid.trim())
        .status()
        .unwrap();
    assert!(stop.success(), "the server was stopped by the start");
}

#[test]
fn a_server_that_exits_or_never_answers_is_named_and_not_left_running() {
    for (server, at_least, at_most) in [
        ("exit 1", 0, 5),
        ("echo $$ > \"$HOME/pid\"\nexec /bin/sleep 60", 19, 40),
    ] {
        let home = home(free_port());
        let (code, out, took) = open(&home, server);
        assert_eq!(code, 2, "{out}");
        assert!(out.contains("another program may use it"), "{out}");
        assert!((at_least..at_most).contains(&took.as_secs()), "{took:?}");
        assert_eq!(home.read("day/web.json"), "{}");
        assert!(!home.base.join("opened").exists());
        if let Ok(pid) = std::fs::read_to_string(home.base.join("pid")) {
            let alive = std::process::Command::new("/bin/kill")
                .args(["-0", pid.trim()])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(!alive.success(), "the silent server still runs");
        }
    }
}
