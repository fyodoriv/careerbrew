//! Local stand-ins for a watcher holding its lock and an HTTP health endpoint.
//! Each child exits with its temporary home or after a bounded lifetime.
use crate::common::Home;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{Duration, Instant},
};

pub fn launcher(h: &Home) -> PathBuf {
    let script = h._dir.path().join("fixture-child");
    let runner = h._dir.path().join("fixture-tests");
    if script.is_file() {
        return script;
    }
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), runner).unwrap();
    fs::write(
        &script,
        r#"#!/bin/sh
case "$*" in
  "-m careerbrew.day.watch") export STEP_CHILD=watch ;;
  "-m careerbrew serve --port "*)
    [ "$STEP_FAIL_WEB" = yes ] && exit 3
    export STEP_CHILD="$5" ;;
  "serve --port "*) export STEP_CHILD="$3" ;;
  *) exit 97 ;;
esac
exec "${0%/*}/fixture-tests" --exact server::run_child
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[test]
fn run_child() {
    let Ok(mode) = std::env::var("STEP_CHILD") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CAREERBREW_HOME").unwrap());
    let until = Instant::now() + Duration::from_secs(60);
    let active = || root.is_dir() && Instant::now() < until;
    if mode == "watch" {
        let lock = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(root.join("day/watch.lock"))
            .unwrap();
        lock.lock().unwrap();
        while active() {
            std::thread::sleep(Duration::from_millis(100));
        }
        return;
    }
    let listener = TcpListener::bind(("127.0.0.1", mode.parse::<u16>().unwrap())).unwrap();
    if let Some(path) = std::env::var_os("CAREERBREW_FRONT_MARKER") {
        writeln!(
            fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(path)
                .unwrap(),
            "started"
        )
        .unwrap();
    }
    listener.set_nonblocking(true).unwrap();
    while active() {
        match listener.accept() {
            Ok((mut stream, _)) => {
                // An accepted socket can inherit the listener's nonblocking
                // mode. Wait for the whole request before acknowledging it.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = [0; 4096];
                let mut used = 0;
                while let Ok(n @ 1..) = stream.read(&mut request[used..]) {
                    used += n;
                    if request[..used].windows(4).any(|w| w == b"\r\n\r\n") {
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}",
                        );
                        break;
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(e) => panic!("{e}"),
        }
    }
}
