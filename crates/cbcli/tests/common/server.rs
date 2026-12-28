//! Local stand-ins for a watcher holding its lock and an HTTP health endpoint.
//! Each child exits with its temporary home or after a bounded lifetime.
use super::common::Home;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{Duration, Instant},
};

/// A built web app and `launcher` as the named front, for a test whose
/// `start` must launch a server. Neither is an input of a recorded case.
#[allow(dead_code)]
pub fn named_front(h: &mut Home) {
    let checkout = h._dir.path().join("fixture-checkout");
    let dist = checkout.join("web/dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
    let front = launcher(h);
    for (name, value) in [
        ("CAREERBREW_NATIVE_REPO", checkout),
        ("CAREERBREW_WEB_BIN", front),
    ] {
        h.env
            .push((name.to_owned(), value.to_str().unwrap().to_owned()));
        h.unrecorded.push(name);
    }
}

/// `named_front` for `start`, which refuses another checkout: the web app is
/// named by itself and the checkout stays the built one.
#[allow(dead_code)]
pub fn named_front_here(h: &mut Home) {
    let dist = h._dir.path().join("fixture-dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
    let front = launcher(h);
    for (name, value) in [("CAREERBREW_WEB_DIST", dist), ("CAREERBREW_WEB_BIN", front)] {
        h.env
            .push((name.to_owned(), value.to_str().unwrap().to_owned()));
        h.unrecorded.push(name);
    }
}

pub fn launcher(h: &Home) -> PathBuf {
    let script = h._dir.path().join("fixture-child");
    let runner = h._dir.path().join("fixture-tests");
    if script.is_file() {
        return script;
    }
    std::os::unix::fs::symlink(std::env::current_exe().unwrap(), runner).unwrap();
    // Give the synthetic server the same process name and serve argument
    // as the real listener. libtest treats serve as another exact filter.
    std::os::unix::fs::symlink(
        std::env::current_exe().unwrap(),
        h._dir.path().join("web-component"),
    )
    .unwrap();
    // libtest omits the crate name but keeps the enclosing suite module.
    let (_, module) = module_path!().split_once("::").unwrap();
    fs::write(
        &script,
        format!(
            r#"#!/bin/sh
case "$*" in
  "-m careerbrew.day.watch") export STEP_CHILD=watch ;;
  "-m careerbrew serve --port "*)
    [ "$STEP_FAIL_WEB" = yes ] && exit 3
    export STEP_CHILD="$5" ;;
  "serve --port "*)
    [ "$STEP_FAIL_WEB" = yes ] && exit 3
    export STEP_CHILD="$3" ;;
  *) exit 97 ;;
esac
if [ "$STEP_CHILD" != watch ] && [ -z "$STEP_RECORD_REQUEST" ] && [ -n "$CAREERBREW_WEB_BIN$STEP_SLOW_SERVER" ]; then
  exec "${{0%/*}}/web-component" serve --exact {module}::run_child
fi
exec "${{0%/*}}/fixture-tests" --exact {module}::run_child
"#,
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

// The CLI starts the server as a separate process. Its port can still
// be busy after the parent has probed it. Only retry that transient error.
fn bind_with_retry(
    mut bind: impl FnMut() -> std::io::Result<TcpListener>,
) -> std::io::Result<TcpListener> {
    for _ in 0..50 {
        match bind() {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                std::thread::sleep(Duration::from_millis(20))
            }
            result => return result,
        }
    }
    bind()
}

#[test]
fn a_transient_port_collision_recovers() {
    let mut held = Some(TcpListener::bind(("127.0.0.1", 0)).unwrap());
    let address = held.as_ref().unwrap().local_addr().unwrap();
    let mut attempts = 0;
    let server = bind_with_retry(|| {
        attempts += 1;
        let listener = TcpListener::bind(address);
        drop(held.take());
        listener
    })
    .unwrap();
    assert_eq!(server.local_addr().unwrap(), address);
    assert_eq!(attempts, 2);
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
    let port = mode.parse::<u16>().unwrap();
    let listener = bind_with_retry(|| TcpListener::bind(("127.0.0.1", port))).unwrap();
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
    let mut first = true;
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
                        if std::env::var_os("STEP_RECORD_REQUEST").is_some()
                            && String::from_utf8_lossy(&request[..used])
                                .contains("synthetic-rust-token-0123456789")
                        {
                            fs::write(root.join("received-token"), b"yes").unwrap();
                        }
                        if std::env::var_os("STEP_SLOW_SERVER").is_some() {
                            writeln!(
                                fs::OpenOptions::new()
                                    .create(true)
                                    .append(true)
                                    .open(root.join("pings"))
                                    .unwrap(),
                                "ping"
                            )
                            .unwrap();
                            if first {
                                first = false;
                                std::thread::sleep(Duration::from_secs(3));
                            }
                        }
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
