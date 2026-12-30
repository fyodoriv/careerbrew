//! Native runs that must end in bounded time: the review watch cycle (#2321)
//! and `open` over a listener lookup that fails or hangs (#2323).
//! All data is made up. No Python runs.

#[path = "port_home/deadline.rs"]
mod deadline;
mod port_home;

use port_home::{Home, BIN};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A child that is killed when the test ends, also on a failed check.
struct Kill(Child);

impl Kill {
    /// The exit status, or `None` after `limit` (the child is then killed).
    fn wait(&mut self, limit: Duration) -> Option<ExitStatus> {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            if let Some(status) = self.0.try_wait().unwrap() {
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
}

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The native binary over `home`, as `Home::run_with` sets it up.
fn native(home: &Home, now: &str, args: &[&str]) -> Command {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin")
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_NOW", now)
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .stdin(Stdio::null());
    command
}

/// A certificate for this machine, signed by a CA that the binary is told of.
fn test_tls(dir: &Path) -> Arc<rustls::ServerConfig> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    // Own settings: the system's may mark a CA twice, which rustls refuses.
    let config =
        "[req]\ndistinguished_name=name\n[name]\n[ca]\nbasicConstraints=critical,CA:TRUE\n";
    fs::write(dir.join("ca.cnf"), config).unwrap();
    let extensions = "subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n";
    fs::write(dir.join("server.ext"), extensions).unwrap();
    for args in [
        "req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=Test-CA -config ca.cnf -extensions ca -keyout ca.key -out ca.pem",
        "req -newkey rsa:2048 -nodes -subj /CN=localhost -keyout server.key -out server.csr",
        "x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 2 -extfile server.ext -out server.pem",
    ] {
        let mut openssl = Command::new("openssl");
        let out = openssl.current_dir(dir).args(args.split(' ')).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let cert = CertificateDer::from_pem_file(dir.join("server.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap();
    let server = rustls::ServerConfig::builder().with_no_client_auth();
    Arc::new(server.with_single_cert(vec![cert], key).unwrap())
}

/// An HTTPS GitHub that answers the first two pull request reads after `first`
/// and each later one after `later`, with a
/// 403 (one request per question, state unknown). Other paths answer at once.
fn slow_github(
    tls: Arc<rustls::ServerConfig>,
    [first, later]: [Duration; 2],
    pulls: Arc<AtomicUsize>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (tls, pulls) = (tls.clone(), pulls.clone());
            std::thread::spawn(move || {
                let connection = rustls::ServerConnection::new(tls).unwrap();
                let mut stream = rustls::StreamOwned::new(connection, stream);
                let mut reader = BufReader::new(&mut stream);
                let (mut request, mut line) = (String::new(), String::new());
                while reader.read_line(&mut line).unwrap_or(0) > 2 {
                    if request.is_empty() {
                        request = line.clone();
                    }
                    line.clear();
                }
                if request.contains("/pulls/") {
                    let read = pulls.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(if read < 2 { first } else { later });
                }
                // The client may be gone by now.
                let _ = stream.write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                stream.conn.send_close_notify();
                let _ = stream.flush();
            });
        }
    });
    address
}

/// Three review questions on a step with a 1-minute budget. `github` delays the
/// pull request reads; with `op` the token is in `op`, which takes its first
/// number of seconds twice and then its second. The first two rechecks use
/// four seconds of the scaled six-second budget. The third must be cut short.
fn the_cycle_ends_within_the_budget(github: [Duration; 2], op: Option<[u64; 2]>, limit: u64) {
    deadline::in_child(&["day", "loop", "pass", "--json"], |budget| {
        assert_eq!(budget, Duration::from_secs(60));
        budget / 10
    });
    let certs = tempfile::tempdir().unwrap();
    let pulls = Arc::new(AtomicUsize::new(0));
    let api = slow_github(test_tls(certs.path()), github, pulls.clone());
    let token = match op {
        Some(_) => "op://synthetic/item/token",
        None => "env:FIXTURE_REVIEW_AUTH",
    };
    // The mark shows a listing that starts after the shared deadline.
    let listed = certs.path().join("listed");
    let settings = format!(
        "timezone: Etc/UTC\nnotify_events: false\nwork_steps:\n- step: /owner-review\n  review_ask_cycle: /usr/bin/touch {}\n  timeout: 1\n",
        listed.display()
    );
    let connectors =
        format!("connectors:\n- {{kind: github, api: 'https://{api}', token: '{token}'}}\n");
    let questions: Vec<Value> = [41, 42, 43]
        .iter()
        .map(|n| {
            let url = format!("https://127.0.0.1/example/review-demo/pull/{n}");
            json!({"id": format!("q-{n}"), "step": "/owner-review", "text": "Review this PR?",
                "options": [], "pick": "", "createdAt": "2026-11-04T15:00:00+00:00",
                "recheck": format!("careerbrew:review-pr {url}"), "source": "owner",
                "closed": "", "closedAt": ""})
        })
        .collect();
    let day = json!({"day": "2026-11-04", "rows": [], "handled": {}, "questions": questions});
    let home = Home::new(&[
        ("settings.yaml", &settings),
        ("work/connectors.yaml", &connectors),
        ("day/work-2026-11-04.json", &day.to_string()),
    ]);
    let bin = home.base.join("bin");
    fs::create_dir(&bin).unwrap();
    if let Some([first, later]) = op {
        let calls = home.base.join("op.calls");
        program(
            &bin.join("op"),
            &format!(
                "echo x >> '{calls}'\n[ \"$(wc -l < '{calls}')\" -gt 2 ] && exec sleep {later}\nsleep {first}\necho SYNTHETIC-HANG-2321",
                calls = calls.display()
            ),
        );
    }
    let mut command = deadline::command(native(&home, "2026-11-04T15:00:00+00:00", &[]));
    command
        .env("PATH", format!("{}:/usr/bin:/bin:/usr/sbin", bin.display()))
        .env("SSL_CERT_FILE", certs.path().join("ca.pem"))
        .env("NO_PROXY", "*")
        .env("FIXTURE_REVIEW_AUTH", concat!("SYNTHETIC", "-HANG-2321"))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let started = Instant::now();
    let mut pass = Kill(command.spawn().unwrap());

    let ended = pass.wait(Duration::from_secs(15));
    let took = started.elapsed();

    assert!(ended.is_some(), "the pass did not end");
    let (_, said, _) = deadline::result(&home);
    let result: Value = serde_json::from_str(&said).unwrap_or_else(|_| panic!("{said}"));
    assert_eq!(result["steps"][0]["step"], "/owner-review", "{said}");
    assert_eq!(result["steps"][0]["result"], "failed", "{said}");
    assert!(!listed.exists(), "the listing ran after the deadline");
    assert!(pulls.load(Ordering::SeqCst) >= 2, "the slow reads began");
    let third = if op.is_some() {
        fs::read_to_string(home.base.join("op.calls"))
            .unwrap()
            .lines()
            .count()
    } else {
        pulls.load(Ordering::SeqCst)
    };
    assert_eq!(
        third, 3,
        "the last slow read must start before the deadline"
    );
    assert!(
        took < Duration::from_secs(limit),
        "a 60 s budget took {took:?}"
    );
}

/// An executable shell script.
fn program(path: &Path, script: &str) {
    fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// #2321: a slow read gets only the time that is left. Without that, the third
/// read would run for another 20 seconds.
#[test]
fn the_review_cycle_ends_within_the_step_budget_over_a_slow_github() {
    let github = [2, 20].map(Duration::from_secs);
    the_cycle_ends_within_the_budget(github, None, 10);
}

/// #2321: so does a slow token tool.
#[test]
fn the_review_cycle_ends_within_the_step_budget_over_a_slow_token_tool() {
    the_cycle_ends_within_the_budget([Duration::ZERO; 2], Some([2, 20]), 10);
}

/// Kills `pid` when its command line holds `want`. macOS has no `/proc`.
fn kill_if(pid: &str, want: &str) {
    let line = match fs::read(format!("/proc/{pid}/cmdline")) {
        Ok(raw) => String::from_utf8_lossy(&raw).replace('\0', " "),
        Err(_) => Command::new("/bin/ps")
            .args(["-o", "command=", "-p", pid])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default(),
    };
    if !pid.is_empty() && line.contains(want) {
        let _ = Command::new("/bin/kill").arg(pid).status();
    }
}

fn tracked_pid(data: &Path) -> Option<u64> {
    let text = fs::read_to_string(data.join("day/web.json")).ok()?;
    serde_json::from_str::<Value>(&text).ok()?["pid"].as_u64()
}

/// Stops the new web server and a hung stand-in's `sleep` when the test ends.
struct Leftovers(PathBuf, u16, PathBuf);

impl Drop for Leftovers {
    fn drop(&mut self) {
        let pid = tracked_pid(&self.0).map_or_else(String::new, |pid| pid.to_string());
        kill_if(&pid, &format!("serve --port {}", self.1));
        let sleeper = fs::read_to_string(&self.2).unwrap_or_default();
        kill_if(sleeper.trim(), "sleep 60");
    }
}

/// A home with a built web app and a stored token, for one server on `port`.
fn web_home(port: u16) -> Home {
    let settings = format!("serve_port: {port}\ntimezone: Etc/UTC\n");
    let token =
        r#"{"token":"synthetic-hang-token-0123456789","created":"2026-11-20T09:00:00+00:00"}"#;
    let home = Home::new(&[("settings.yaml", &settings), ("day/web-token.json", token)]);
    let dist = home.base.join("checkout/web/dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
    home
}

fn web(home: &Home, args: &[&str]) -> Command {
    let mut command = native(home, "2026-11-20T10:00:00+00:00", args);
    command.env("CAREERBREW_NATIVE_REPO", home.base.join("checkout"));
    command
}

fn real_lsof() -> &'static str {
    ["/usr/bin/lsof", "/usr/sbin/lsof"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .expect("lsof is installed")
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// `open` in `home` with an `lsof` whose first `fails` runs do `first`: its exit
/// status within 45 s, and what it said.
fn open_with_a_first_lookup(home: &Home, fails: u32, first: &str) -> (ExitStatus, String) {
    let bin = home.base.join("bin");
    fs::create_dir(&bin).unwrap();
    let asked = home.base.join("asked");
    let real = real_lsof();
    program(
        &bin.join("lsof"),
        &format!(
            "echo x >> '{asked}.calls'\n[ \"$(wc -l < '{asked}.calls')\" -gt {fails} ] && exec {real} \"$@\"\necho $$ > '{asked}'\n{first}",
            asked = asked.display()
        ),
    );
    let output = home.base.join("open.out");
    let file = fs::File::create(&output).unwrap();
    let mut command = web(home, &["open"]);
    command
        .env("PATH", format!("{}:/usr/bin:/bin:/usr/sbin", bin.display()))
        .env("BROWSER", "/bin/echo")
        .stdout(file.try_clone().unwrap())
        .stderr(file);
    let mut open = Kill(command.spawn().unwrap());

    let ended = open.wait(Duration::from_secs(45));

    let said = fs::read_to_string(&output).unwrap();
    assert!(asked.is_file(), "the lookup was not reached: {said}");
    let status = ended.unwrap_or_else(|| panic!("open did not end in 45 s: {said}"));
    (status, said)
}

/// Runs `open` over an old server while the first `lsof` runs `first`. Python
/// gives a lookup 10 s, then asks again and replaces the server. A `hung` old
/// server is the tracked one and answers nothing.
fn open_replaces_the_old_server_after(first: &str, hung: bool, fails: u32) {
    let real = real_lsof();
    let port = free_port();
    let other = web_home(port);
    let mut serve = web(&other, &["serve", "--port", &port.to_string()]);
    serve.stdout(Stdio::null()).stderr(Stdio::null());
    let mut old = Kill(serve.spawn().unwrap());
    let until = Instant::now() + Duration::from_secs(20);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < until, "the old server did not start");
        std::thread::sleep(Duration::from_millis(100));
    }

    let home = web_home(port);
    if hung {
        fs::create_dir_all(home.data.join("day")).unwrap();
        let state = json!({"pid": old.0.id(), "port": port});
        fs::write(home.data.join("day/web.json"), state.to_string()).unwrap();
        // Stopped, it still holds the port and answers nothing.
        let stop = ["-STOP", &old.0.id().to_string()];
        assert!(Command::new("/bin/kill")
            .args(stop)
            .status()
            .unwrap()
            .success());
    }
    let _leftovers = Leftovers(home.data.clone(), port, home.base.join("asked"));
    let (status, said) = open_with_a_first_lookup(&home, fails, first);
    assert!(status.success(), "{said}");
    assert!(old.0.try_wait().unwrap().is_some(), "the old server runs");
    let new = tracked_pid(&home.data).expect("a tracked server");
    assert_ne!(new, u64::from(old.0.id()));
    let out = Command::new(real)
        .args(["-nP", "-t", &format!("-iTCP:{port}"), "-sTCP:LISTEN"])
        .output()
        .unwrap();
    let listeners = String::from_utf8_lossy(&out.stdout);
    assert_eq!(listeners.trim(), new.to_string(), "one listener, tracked");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let request = format!(
        "GET /api/overview HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: synthetic-hang-token-0123456789\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    assert!(line.contains(" 200 "), "{line}");
}

/// #2323: a lookup that never answers gets a time limit and a second try.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "only Linux asks the lsof on PATH")]
fn open_outlasts_a_listener_lookup_that_hangs() {
    open_replaces_the_old_server_after("exec sleep 60", false, 1);
}

/// #2323: the limit also holds when a child of the lookup keeps its output open.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "only Linux asks the lsof on PATH")]
fn open_outlasts_a_lookup_whose_child_keeps_the_pipe() {
    let asked = "\"${0%/bin/lsof}/asked\"";
    let first = format!("sleep 60 &\necho $! > {asked}\nexit 0");
    open_replaces_the_old_server_after(&first, false, 1);
}

/// #2323: a lookup that fails is asked again while the port stays taken.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "only Linux asks the lsof on PATH")]
fn open_retries_a_listener_lookup_that_fails() {
    open_replaces_the_old_server_after("echo busy >&2; exit 1", false, 1);
}

/// #2323: the second try replaces a tracked server that no longer answers.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "only Linux asks the lsof on PATH")]
fn open_retries_and_replaces_a_tracked_server_that_hangs() {
    // A tracked server that hangs is also looked up while its pings are tried,
    // before the lookup that decides what to stop.
    open_replaces_the_old_server_after("echo busy >&2; exit 1", true, 6);
}

/// #2323: the second try names a program that is not a careerbrew server.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "only Linux asks the lsof on PATH")]
fn open_retries_and_names_a_program_that_is_not_careerbrew() {
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let home = web_home(port);
    let (status, said) = open_with_a_first_lookup(&home, 1, "echo busy >&2; exit 1");
    assert!(!status.success(), "{said}");
    let want = format!(
        "pid {} uses it and is not a careerbrew server",
        std::process::id()
    );
    assert!(said.contains(&want), "{said}");
}

/// #2398: the lookup of this user's own processes can fail alone. It is asked
/// again, so the old server is still replaced.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "only Linux asks the lsof on PATH")]
fn open_retries_an_owner_lookup_that_fails() {
    // Every run reaches this script, and only the first `-u` run fails.
    let first = format!(
        "case \" $* \" in *' -u '*) [ -e \"${{0%/bin/lsof}}/owner\" ] || {{ : >\"${{0%/bin/lsof}}/owner\"; echo busy >&2; exit 1; }} ;; esac\nexec {} \"$@\"",
        real_lsof()
    );
    open_replaces_the_old_server_after(&first, false, u32::MAX);
}
