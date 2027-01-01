//! rust-28a native handlers: "open" and "notify.open" against a
//! running web app, with a process-level harness: a free port, the Python
//! server started once by Python's own `careerbrew open`, a fake browser that
//! logs each link, and a stop guard that ends the server even when a check
//! fails. A first run (no token) writes the first one, as Python does.
mod common;
#[path = "common/oracle.rs"]
#[allow(dead_code)]
mod oracle;
#[path = "common/server.rs"]
mod server;
use oracle::prepare_setup;

use careerbrew_vault::{store::Store, synthetic::key_for_data};
use common::*;
use std::path::{Path, PathBuf};
use std::process::Command;

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// Keeps the data folder plaintext, so the test can read the server's pid.
const PLAIN: (&str, &str) = (".plaintext", "");

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// A browser that logs each link it gets and exits 0 (`tests/e2e/lib.sh`).
fn fake_browser(dir: &Path) -> (PathBuf, PathBuf) {
    let log = dir.join("browser.log");
    let bin = dir.join("fake-browser");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\nexit 0\n",
            log.display()
        ),
    )
    .unwrap();
    let done = Command::new("/bin/chmod")
        .arg("+x")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(done.status.success());
    (bin, log)
}

/// One record of the home, opened with its key when it is sealed.
fn stored(data: &Path, key: &str, rel: &str) -> Option<String> {
    let keys = |create| key_for_data(data, Path::new(key), create);
    Store::new(data, true, &keys)
        .read_text(&data.join(rel), None, false)
        .ok()?
}

/// Stops the server `day/web.json` tracks when the test ends.
struct Server(PathBuf, String);

impl Server {
    fn of(h: &Home) -> Self {
        Server(h.data.clone(), h.key.clone())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let text = stored(&self.0, &self.1, "day/web.json").unwrap_or_default();
        let pid = text
            .split("\"pid\":")
            .nth(1)
            .map(|rest| {
                rest.trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
            })
            .unwrap_or_default();
        if !pid.is_empty() {
            let _ = Command::new("/bin/kill").arg(&pid).output();
        }
    }
}

/// `Server` for the Rust server: it stops a tracked pid only when that pid
/// runs `careerbrew-native serve` on the test's port, never a seeded one.
struct RustServer(PathBuf, u16);

impl Drop for RustServer {
    fn drop(&mut self) {
        let pid = tracked_pid(&self.0);
        if command_line(&pid).contains(&format!("careerbrew-native serve --port {}", self.1)) {
            let _ = Command::new("/bin/kill").arg(&pid).output();
        }
    }
}

/// The command line of `pid`. The Linux runner has no `ps`; macOS has no
/// `/proc`.
fn command_line(pid: &str) -> String {
    match std::fs::read(format!("/proc/{pid}/cmdline")) {
        Ok(raw) => String::from_utf8_lossy(&raw).replace('\0', " "),
        Err(_) => Command::new("/bin/ps")
            .args(["-o", "command=", "-p", pid])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default(),
    }
}

struct Run {
    code: Option<i32>,
    stdout: String,
    links: Vec<String>,
    events: Vec<String>,
    /// Not part of a saved answer: only a native run is asked about it.
    stderr: String,
}

/// A built web app and a named front (`CAREERBREW_WEB_BIN`) that is the
/// stand-in server, which is also the checkout's Python.
fn stub_front(h: &mut Home) {
    server::named_front(h);
    let child = server::launcher(h);
    with_env(h, "CAREERBREW_NATIVE_PYTHON", child.to_str().unwrap());
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// One run with the fake browser: Python (`CAREERBREW_NATIVE=off`) or the
/// native binary. Returns only what this run added to the logs.
fn run(home: &Home, browser: &(PathBuf, PathBuf), args: &[&str], native: bool) -> Run {
    // Without it, the native opener would fall back to the real browser.
    assert!(browser.0.is_file(), "the fake browser is missing");
    let events_path = home.data.join("logs/events.jsonl");
    let links_before = lines(&browser.1).len();
    let events_before = lines(&events_path).len();
    let mut cmd = if native {
        let mut cmd = Command::new(BIN);
        cmd.args(args);
        base(&mut cmd, home);
        cmd
    } else {
        let mut cmd = python(home, args);
        cmd.env("CAREERBREW_NATIVE", "off");
        cmd
    };
    let out = cmd.env("BROWSER", &browser.0).output().unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8(out.stdout).unwrap(),
        links: lines(&browser.1)[links_before..].to_vec(),
        // The server and its warmer write to the same log at any time: keep
        // only the command's own rows.
        events: lines(&events_path)[events_before..]
            .iter()
            .filter(|row| row.contains("\"cli."))
            .map(|row| normalize(row))
            .collect(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

// Save the link structure, never a token or an ephemeral port.
fn reference(home: &Home, browser: &(PathBuf, PathBuf), args: &[&str]) -> Run {
    let text = std::fs::read_to_string(home.data.join("day/web-token.json")).unwrap();
    let token: serde_json::Value = serde_json::from_str(&text).unwrap();
    let token = token["token"].as_str().unwrap();
    assert!(!token.is_empty());
    let settings = std::fs::read_to_string(home.data.join("settings.yaml")).unwrap();
    let port = settings
        .lines()
        .find_map(|s| s.strip_prefix("serve_port: "))
        .unwrap();
    let saved = oracle::answer(&oracle::next_case(), oracle::start(home, args), || {
        let out = run(home, browser, args, false);
        assert!(out.links.iter().all(|link| link.contains(token)));
        let text = serde_json::to_string(&(out.code, out.stdout, out.links, out.events))
            .unwrap()
            .replace(token, "<token>")
            .replace(port, "<port>");
        serde_json::json!([args, text])
    });
    assert_eq!(saved[0], serde_json::json!(args));
    let (code, stdout, links, events) = serde_json::from_str(
        &saved[1]
            .as_str()
            .unwrap()
            .replace("<token>", token)
            .replace("<port>", port),
    )
    .unwrap();
    Run {
        code,
        stdout,
        links,
        events,
        stderr: String::new(),
    }
}

fn first_run(h: &Home, browser: &(PathBuf, PathBuf)) -> Run {
    if oracle::recording() {
        return run(h, browser, &["open"], false);
    }
    let token = h._dir.path().file_name().unwrap().to_str().unwrap();
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    let state = serde_json::json!({"token":token,"created":"2026-11-20T09:00:00+00:00"});
    std::fs::write(h.data.join("day/web-token.json"), state.to_string()).unwrap();
    run(h, browser, &["open"], true)
}

fn same(home: &Home, browser: &(PathBuf, PathBuf), args: &[&str], label: &str) {
    let want = reference(home, browser, args);
    let got = run(home, browser, args, true);
    assert_ne!(got.code, Some(64), "{label}: refused natively");
    assert_eq!(want.code, got.code, "{label}: exit code");
    assert_eq!(want.stdout, got.stdout, "{label}: stdout");
    assert_eq!(want.links, got.links, "{label}: browser links");
    assert_eq!(want.links.len(), 1, "{label}: one link each");
    assert_eq!(want.events, got.events, "{label}: events");
}

#[test]
fn open_and_notify_open_reuse_the_running_web_app() {
    let port = free_port().to_string();
    let setting = Box::leak(format!("serve_port: {port}\ntimezone: Etc/UTC\n").into_boxed_str());
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(vec![("settings.yaml", &*setting), PLAIN].into_boxed_slice());
    let mut h = prepare_setup(&Setup {
        id: "rust28a-open",
        cli: &[],
        files,
    });
    h.aliases
        .push((format!("serve_port: {port}"), "serve_port: <port>"));
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    stub_front(&mut h);
    let browser = fake_browser(&h.home);
    let _server = Server::of(&h);
    // Reuse the tracked server for all subsequent calls.
    let first = first_run(&h, &browser);
    assert_eq!(first.code, Some(0), "start: {}", first.stdout);
    same(&h, &browser, &["open"], "open");
    same(
        &h,
        &browser,
        &["open", "--view", "dashboard"],
        "open --view",
    );
    same(
        &h,
        &browser,
        &["open", "--view", "/week/"],
        "open --view slashes",
    );
    same(&h, &browser, &["notify", "open"], "notify.open");
}

#[test]
fn open_starts_and_reuses_the_selected_native_front() {
    const TOKEN: &str = "synthetic-open-token-0123456789";
    let port = free_port();
    let settings = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let files: &'static [(&'static str, &'static str)] = Box::leak(
        vec![
            ("settings.yaml", &*settings),
            PLAIN,
            (
                "day/web-token.json",
                r#"{"token":"synthetic-open-token-0123456789","created":"2026-11-20T09:00:00+00:00"}"#,
            ),
        ]
        .into_boxed_slice(),
    );
    let mut h = prepare_setup(&Setup {
        id: "native-open-start",
        cli: &[],
        files,
    });
    let checkout = h._dir.path().join("fixture-checkout");
    let dist = checkout.join("web/dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
    let binary = server::launcher(&h);
    let marker = h.home.join("front.log");
    with_env(&mut h, "CAREERBREW_WEB_BIN", binary.to_str().unwrap());
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap());
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", binary.to_str().unwrap());
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    with_env(&mut h, "CAREERBREW_FRONT_MARKER", marker.to_str().unwrap());

    let browser = fake_browser(&h.home);
    let _server = Server::of(&h);
    let first = run(&h, &browser, &["open"], true);
    assert_eq!(first.code, Some(0), "native open must start the front");
    assert!(
        first.stderr.contains("fix: unset CAREERBREW_WEB_BIN"),
        "a start from a named front says so: {}",
        first.stderr
    );
    let tracked = std::fs::read(h.data.join("day/web.json")).unwrap();
    let second = run(&h, &browser, &["open"], true);
    assert_eq!(second.code, Some(0));
    assert_eq!(std::fs::read(h.data.join("day/web.json")).unwrap(), tracked);
    assert_eq!(lines(&marker), ["started"]);
    assert_eq!(first.links.len(), 1);
    assert_eq!(first.links, second.links);
    assert!(!first.stdout.contains(TOKEN) && !second.stdout.contains(TOKEN));
    assert!(first.links[0].ends_with(&format!("&token={TOKEN}")));

    std::fs::write(h.data.join("sensitive-terms.txt"), "quillstone\n").unwrap();
    let viewed = run(&h, &browser, &["open", "--view", "quillstone"], true);
    assert_eq!(viewed.code, Some(0));
    assert!(viewed.stdout.ends_with("/#/[REDACTED]\n"));
    assert!(!viewed.stdout.contains("quillstone"));
    assert_eq!(viewed.links.len(), 1);
    assert!(viewed.links[0].contains("/#/quillstone&token="));
}

/// What one first run leaves behind, with its random token and port masked.
fn first_token_run(home: &Home, out: &Run, port: &str) -> serde_json::Value {
    use std::os::unix::fs::PermissionsExt;
    let path = home.data.join("day/web-token.json");
    let text = stored(&home.data, &home.key, "day/web-token.json").unwrap();
    let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
    let token = saved["token"].as_str().unwrap();
    assert_eq!(token.len(), 43, "token_urlsafe(32)");
    assert!(!out.stdout.contains(token), "the token must not be printed");
    let events: Vec<String> = lines(&home.data.join("logs/events.jsonl"))
        .iter()
        .filter(|row| row.contains("\"cli.") || row.contains("\"web.token\""))
        .map(|row| normalize(row))
        .collect();
    assert!(events.iter().all(|row| !row.contains(token)));
    let links: Vec<String> = out
        .links
        .iter()
        .map(|link| link.replace(token, "<token>").replace(port, "<port>"))
        .collect();
    serde_json::json!({
        "code": out.code,
        "stdout": out.stdout.replace(port, "<port>"),
        "links": links,
        "events": events,
        "created": saved["created"],
        "keys": saved.as_object().unwrap().keys().collect::<Vec<_>>(),
        "sealed": std::fs::read(&path).unwrap() != text.as_bytes(),
        "mode": std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
    })
}

#[test]
fn open_and_notify_open_write_the_first_token_as_python_does() {
    let cases: [(&'static str, &[&str], bool); 3] = [
        ("first-open", &["open"], false),
        ("first-notify", &["notify", "open"], false),
        ("first-open-sealed", &["open"], true),
    ];
    for (id, args, sealed) in cases {
        let port = free_port().to_string();
        let setting =
            Box::leak(format!("serve_port: {port}\ntimezone: Etc/UTC\n").into_boxed_str());
        let mut files = vec![("settings.yaml", &*setting)];
        let cli: &'static [&'static [&'static str]] = if sealed {
            &[&["machine", "set", "personal"], &["data", "encrypt"]]
        } else {
            files.push(PLAIN);
            &[]
        };
        let mut h = prepare_setup(&Setup {
            id,
            cli,
            files: Box::leak(files.into_boxed_slice()),
        });
        h.aliases
            .push((format!("serve_port: {port}"), "serve_port: <port>"));
        with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
        stub_front(&mut h);
        // Outside the restored folder, so `restore` keeps it.
        let browser = fake_browser(h._dir.path());
        let server = Server::of(&h);
        let want = oracle::answer(&oracle::next_case(), oracle::start(&h, args), || {
            let out = run(&h, &browser, args, false);
            first_token_run(&h, &out, &port)
        });
        // The recorder also compares live, from the same starting home.
        if oracle::recording() {
            drop(server);
            let address = format!("127.0.0.1:{port}");
            while std::net::TcpStream::connect(&address).is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            restore(&h);
        }
        let _server = Server::of(&h);
        let out = run(&h, &browser, args, true);
        if sealed {
            let raw = std::fs::read(h.data.join("day/web-token.json")).unwrap();
            let text = stored(&h.data, &h.key, "day/web-token.json").unwrap();
            let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
            let token = saved["token"].as_str().unwrap().as_bytes();
            assert!(!raw.windows(token.len()).any(|part| part == token));
        }
        // Python leaves the mode to the umask. The native file is private (#2063).
        let mut want = want;
        want["mode"] = 0o600.into();
        assert_eq!(first_token_run(&h, &out, &port), want, "{id}");
    }
}

/// A web state with no usable token once handed `open` to Python. The token
/// is adopted or written natively, as `server._token` does (#1952).
#[test]
fn open_adopts_or_writes_the_token_it_needs() {
    // Stop immediately before spawn so the replacement cannot overwrite the old state.
    let setting = Box::leak(format!("serve_port: {}\n", free_port()).into_boxed_str());
    let state = r#"{"pid":999999,"port":1,"token":"synthetic-old-token-0123456789"}"#;
    let old = rust_home(
        "rust28a-before-restart",
        vec![("settings.yaml", &*setting), PLAIN, ("day/web.json", state)],
    );
    std::fs::create_dir_all(old.data.join("logs/web.log")).unwrap();
    let stopped = run(&old, &fake_browser(&old.home), &["open"], true);
    assert!(matches!(stopped.code, Some(1 | 2)));
    let read = |name: &str| {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(old.data.join(name)).unwrap())
            .unwrap()
    };
    assert_eq!(
        read("day/web.json"),
        serde_json::json!({"pid":999999,"port":1})
    );
    assert_eq!(
        read("day/web-token.json")["token"],
        "synthetic-old-token-0123456789"
    );

    for (id, path, text, kept) in [
        (
            "rust28a-token-adopt",
            "day/web.json",
            r#"{"token":"synthetic-old-token-0123456789"}"#,
            Some("synthetic-old-token-0123456789"),
        ),
        (
            "rust28a-token-tracked",
            "day/web.json",
            r#"{"pid":999999,"port":1}"#,
            None,
        ),
        ("rust28a-token-unusable", "day/web-token.json", "{}", None),
    ] {
        let port = free_port();
        let setting = Box::leak(format!("serve_port: {port}\n").into_boxed_str());
        let h = rust_home(id, vec![("settings.yaml", &*setting), PLAIN, (path, text)]);
        let browser = fake_browser(&h.home);
        let _server = RustServer(h.data.clone(), port);
        let out = run(&h, &browser, &["open"], true);
        assert_eq!(out.code, Some(0), "{id}: {}{}", out.stdout, out.stderr);
        let saved = std::fs::read_to_string(h.data.join("day/web-token.json")).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
        let tok = saved["token"].as_str().unwrap();
        assert!(tok.len() >= 20 && kept.is_none_or(|old| old == tok), "{id}");
        assert!(out.links[0].ends_with(&format!("&token={tok}")), "{id}");
        let state = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
        assert!(!state.contains("token"), "{id}: {state}");
    }
}

#[test]
fn open_and_notify_open_refuse_before_their_first_write() {
    // A named front that does not exist: no server could start, so no token
    // is written.
    let mut h = prepare_setup(&Setup {
        id: "refuse-no-front",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    with_env(&mut h, "CAREERBREW_WEB_BIN", "/nonexistent/front");
    says(&h, &["open"], "No web server can start here");
    assert!(!h.data.join("day/web-token.json").exists());
    // A notification id the store does not hold.
    says(&h, &["notify", "open", "n1"], "no notification n1");
    says(&h, &["notify", "open", "né1"], "no notification né1");
}

/// A damaged file refuses, names what to fix and keeps its bytes (#1952).
#[test]
fn open_refuses_a_damaged_file_and_names_it() {
    for (id, path, args, want) in [
        (
            "refuse-state",
            "day/web.json",
            &["open"][..],
            "The saved web server",
        ),
        (
            "refuse-token",
            "day/web-token.json",
            &["open"][..],
            "day/web-token.json cannot be read",
        ),
        (
            "refuse-feed",
            "day/notifications.json",
            &["notify", "open", "n1"][..],
            "day/notifications.json",
        ),
    ] {
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(vec![ZONE, PLAIN, (path, "{")].into_boxed_slice());
        let mut h = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        stub_front(&mut h);
        says(&h, args, want);
        assert_eq!(std::fs::read_to_string(h.data.join(path)).unwrap(), "{");
        if path != "day/web-token.json" {
            assert!(!h.data.join("day/web-token.json").exists());
        }
    }
}

/// A stored token wins over another one in `day/web.json`, as in Python: a
/// server starts with the stored one, and `web.json` keeps no token.
#[test]
fn open_with_a_second_web_token_uses_the_stored_one() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\n").into_boxed_str());
    let h = rust_home(
        "rust28a-second-token",
        vec![
            ("settings.yaml", &*setting),
            PLAIN,
            NATIVE_TOKEN,
            (
                "day/web.json",
                r#"{"token":"synthetic-old-token-0123456789"}"#,
            ),
        ],
    );
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert!(out.links[0].ends_with("token=synthetic-rust-token-0123456789"));
    let state = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
    assert!(!state.contains("token"), "{state}");
    let saved = std::fs::read_to_string(h.data.join("day/web-token.json")).unwrap();
    assert_eq!(saved, NATIVE_TOKEN.1);
}

/// `open --report` says what plain `open` says when no server can start.
#[test]
fn open_report_with_a_damaged_state_says_what_open_says() {
    let mut h = prepare_setup(&Setup {
        id: "refuse-report",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("day/web.json", "{"),
            (
                "out/reports/start-20261130-090000.json",
                r#"{"id":"start-20261130-090000","run":"start","at":"2026-11-30T09:00:00+00:00","seq":1}"#,
            ),
            ("out/reports/start-20261130-090000.html", "<p>page</p>"),
        ],
    });
    stub_front(&mut h);
    says(&h, &["open", "--report", "latest"], "The saved web server");
}

/// A home with one plugin that names a terms file, which may be gone.
fn term_home(id: &'static str, port: u16, terms: Option<&'static str>) -> Home {
    let setting = Box::leak(format!("serve_port: {port}\n").into_boxed_str());
    let mut files = vec![
        ("settings.yaml", &*setting),
        PLAIN,
        NATIVE_TOKEN,
        (
            "plugins.lock.json",
            r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
        ),
        (
            "plugins/example-plugin/careerbrew-plugin.yaml",
            "name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\n",
        ),
    ];
    if let Some(terms) = terms {
        files.push(("plugins/example-plugin/terms.txt", terms));
    }
    rust_home(id, files)
}

/// Two terms of one length that can overlap once blocked `open` for good.
#[test]
fn open_starts_with_plugin_terms_that_can_overlap() {
    let port = free_port();
    let h = term_home("rust28a-term-ties", port, Some("kestrel\nlantern\n"));
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
}

#[test]
fn open_with_a_gone_terms_file_says_how_to_repair_it() {
    let h = term_home("rust28a-term-gone", free_port(), None);
    says(&h, &["open"], "installed plugin example-plugin");
}

/// Sealed data and no key: the sentence is about the key, nothing is written.
#[test]
fn open_with_sealed_data_and_no_key_names_the_key() {
    let h = prepare_setup(&Setup {
        id: "refuse-no-key",
        cli: &[],
        files: &[ZONE, ("settings.yaml", "serve_port: 1024\n")],
    });
    // One sealed file that no key opens.
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(h.data.join("day/web.json"), careerbrew_vault::MAGIC).unwrap();
    let browser = fake_browser(&h.home);
    let mut cmd = Command::new(BIN);
    cmd.arg("open");
    base(&mut cmd, &h);
    let out = cmd
        .env("CAREERBREW_KEY_FILE", h.home.join("no-such-key"))
        .env("CAREERBREW_ENCRYPT", "on")
        .env("BROWSER", &browser.0)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(2), "{said}");
    assert!(said.starts_with("error: the key at "), "{said}");
    assert!(!h.home.join("no-such-key").exists());
    assert!(!h.data.join("day/web-token.json").exists());
    assert!(!h.data.join("day/web.lock").exists());
}

/// A broken setup: one sentence, exit 2, nothing more.
fn says(h: &Home, args: &[&str], want: &str) {
    let out = observe(h, args, &Side::Native);
    assert_eq!(out.code, Some(2), "{args:?}: {}", out.stdout);
    assert!(
        out.stdout.starts_with(&format!("error: {want}")),
        "{args:?}: {}",
        out.stdout
    );
}

#[test]
fn start_and_checkup_only_validate_report_names() {
    let mut h = prepare_setup(&Setup {
        id: "rust28a-handoff",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    oracle::checkup_fixture(&mut h);
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    for args in [
        &["start", "--no-watch", "--no-web", "--no-refresh"][..],
        &["checkup", "--offline"][..],
    ] {
        for (name, refused) in [("résumé.json", false), ("start-20261130-090000.json", true)] {
            restore(&h);
            let dir = h.data.join("out/reports");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(name), r#"{"seq":"bad"}"#).unwrap();
            let out = observe_current(&h, args, &Side::Native);
            assert_eq!(
                out.code == Some(64),
                refused,
                "{args:?} {name} {:?}",
                out.code
            );
        }
    }
}

#[test]
fn start_and_checkup_match_the_recording_without_a_child() {
    let mut h = prepare_setup(&Setup {
        id: "rust28a-handoff",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    oracle::checkup_fixture(&mut h);
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    // Mark a real handoff during recording. During replay validate its
    // arguments and environment without starting the interpreter.
    use std::os::unix::fs::PermissionsExt;
    let child = h._dir.path().join("handoff");
    std::fs::write(
        &child,
        r#"#!/bin/sh
[ "$CAREERBREW_NATIVE" = off ] || exit 97
printf '%s\n' "$@" > "$STEP_MARKER"
[ -n "$STEP_EXEC" ] || exit 63
exec "$STEP_EXEC" "$@"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&child, std::fs::Permissions::from_mode(0o755)).unwrap();
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", child.to_str().unwrap());
    let marker = h._dir.path().join("handoff.args");
    with_env(&mut h, "STEP_MARKER", marker.to_str().unwrap());
    if oracle::recording() {
        with_env(
            &mut h,
            "STEP_EXEC",
            repo().join(".venv/bin/python").to_str().unwrap(),
        );
    }
    // A run page's name holds the wall-clock second, so each side's stamp
    // is masked before comparing.
    same_unstamped(
        &h,
        &["start", "--no-watch", "--no-web", "--no-refresh"],
        "start",
    );
    same_unstamped(&h, &["checkup", "--offline"], "checkup");
}

fn same_unstamped(h: &Home, args: &[&str], label: &str) {
    let marker = h._dir.path().join("handoff.args");
    if marker.exists() {
        std::fs::remove_file(&marker).unwrap();
    }
    let direct = stamp_free(observe(h, args, &Side::Native));
    let handed = marker.is_file();
    assert!(!handed, "{label} started an interpreter");
    let saved = oracle::answer(label, oracle::start(h, args), || {
        let python = stamp_free(observe(h, args, &Side::Python));
        assert_eq!(stamp_free(observe(h, args, &Side::Console)), python);
        assert_eq!(direct, python);
        serde_json::json!({"handoff":handed,"args":args,"python":oracle::result(&python)})
    });
    assert_eq!(saved["args"], serde_json::json!(args));
    assert_ne!(direct.code, Some(64), "{label}: refused natively");
    if args.first() == Some(&"checkup") && repo().join("web/dist/index.html").is_file() {
        oracle::checkup_report(&saved["python"], &direct, label);
    } else {
        assert_eq!(
            oracle::result(&direct),
            saved["python"],
            "{label}: natively"
        );
    }
}

/// Replaces each `-YYYYMMDD-HHMMSS` run page stamp with `-STAMP`.
fn stamp_free(mut seen: Observed) -> Observed {
    fn mask(text: &str) -> String {
        let b = text.as_bytes();
        let mut out = String::new();
        let mut i = 0;
        while i < b.len() {
            let is_stamp = b[i] == b'-'
                && i + 16 <= b.len()
                && b[i + 1..i + 9].iter().all(u8::is_ascii_digit)
                && b[i + 9] == b'-'
                && b[i + 10..i + 16].iter().all(u8::is_ascii_digit);
            if is_stamp {
                out.push_str("-STAMP");
                i += 16;
            } else {
                let ch = text[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }
    seen.stdout = mask(&seen.stdout);
    seen.files = seen.files.iter().map(|f| mask(f)).collect();
    seen.events = seen.events.iter().map(|e| mask(e)).collect();
    seen
}

#[test]
fn serve_execs_the_named_front_whatever_the_saved_setting_says() {
    const OLD: &[(&str, &str)] = &[("settings.yaml", "web_server: python\n")];
    for (settings, front_exists) in [(OLD, true), (&[], true), (&[], false)] {
        let mut home = prepare_setup(&Setup {
            id: "serve-foreground",
            cli: &[],
            files: settings,
        });
        fake_tools(
            &mut home,
            &[
                ("python-stub", r#"printf 'python:%s\n' "$@""#),
                (
                    "web-stub",
                    r#"printf 'web:%s\n' "$@"; printf 'native=%s\n' "$CAREERBREW_NATIVE""#,
                ),
            ],
        );
        let tools = home._dir.path().join("fake-bin");
        let python = tools.join("python-stub");
        let front = tools.join(if front_exists { "web-stub" } else { "missing" });
        let checkout = home._dir.path().join("fixture-checkout");
        let dist = checkout.join("web/dist");
        std::fs::create_dir_all(&dist).unwrap();
        std::fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
        with_env(
            &mut home,
            "CAREERBREW_NATIVE_PYTHON",
            python.to_str().unwrap(),
        );
        with_env(
            &mut home,
            "CAREERBREW_NATIVE_REPO",
            checkout.to_str().unwrap(),
        );
        with_env(&mut home, "CAREERBREW_WEB_BIN", front.to_str().unwrap());

        let notes = home._dir.path().join("serve.stderr");
        restore(&home);
        let result =
            observe_configured(&home, &["serve", "--port", "8799"], &Side::Native, |cmd| {
                cmd.stderr(std::fs::File::create(&notes).unwrap());
            });
        let said = std::fs::read_to_string(&notes).unwrap();
        assert_eq!(
            said.contains("fix: unset CAREERBREW_WEB_BIN"),
            front_exists,
            "{said}"
        );
        if !front_exists {
            assert_eq!(result.code, Some(2), "{}", result.stdout);
            assert!(
                result
                    .stdout
                    .starts_with("error: No web server can start here"),
                "{}",
                result.stdout
            );
            continue;
        }
        assert_eq!(result.code, Some(0));
        let expected = format!(
            "web:serve\nweb:--port\nweb:8799\nweb:--dist\nweb:{}\nnative=\n",
            dist.display()
        );
        assert_eq!(result.stdout, portable(expected, &home.aliases));
        // The count is written before the `exec` (#1682).
        let counted: String =
            std::fs::read_dir(home.home.join(".local/state/careerbrew/handovers"))
                .expect("hand-over count")
                .map(|day| std::fs::read_to_string(day.expect("day file").path()).expect("day"))
                .collect();
        assert_eq!(counted, "serve\tpipe\tnative\n");
    }
}

#[test]
fn start_skips_unregistered_sources_without_python() {
    let h = prepare_setup(&Setup {
        id: "rust28a-nopython",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/sources.yaml",
                "sources: [{kind: sample-unsupported}]\n",
            ),
        ],
    });
    let mut cmd = Command::new(BIN);
    cmd.args(["start", "--no-watch", "--no-web"]);
    base(&mut cmd, &h);
    let out = cmd
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(h.data.join("day/cursors.json").is_file());
}

/// `serve` execs the named front in place: it keeps the binary's pid, so the
/// pid a background start tracks is the one that listens.
#[test]
fn serve_execs_the_front_in_place_and_keeps_the_pid() {
    let mut h = prepare_setup(&Setup {
        id: "rust28a-serve",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    fake_tools(&mut h, &[("front", r#"echo "$$ $1 $2 $3""#)]);
    let front = h._dir.path().join("fake-bin/front");
    stub_front(&mut h);
    with_env(&mut h, "CAREERBREW_WEB_BIN", front.to_str().unwrap());
    for (args, want) in [
        (vec!["serve"], "serve --port 8765"),
        (vec!["serve", "--port", "8999"], "serve --port 8999"),
    ] {
        let mut cmd = Command::new(BIN);
        cmd.args(&args);
        base(&mut cmd, &h);
        let child = cmd.stdout(std::process::Stdio::piped()).spawn().unwrap();
        let pid = child.id();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text.trim(), format!("{pid} {want}"), "{args:?}");
    }
}

const NATIVE_TOKEN: (&str, &str) = (
    "day/web-token.json",
    r#"{"token":"synthetic-rust-token-0123456789","created":"2026-11-20T09:00:00+00:00"}"#,
);

/// A home that names the Rust server, with a built web app and no interpreter.
fn rust_home(id: &'static str, files: Vec<(&'static str, &'static str)>) -> Home {
    let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    let checkout = h._dir.path().join("fixture-checkout");
    let dist = checkout.join("web/dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap());
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    h
}

/// Kills its child when a check fails before the child ended.
struct Child(std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `serve --port 0`: the running child and the port it printed.
fn serve_rust(h: &Home) -> (Child, u16) {
    use std::io::BufRead;
    let mut cmd = Command::new(BIN);
    cmd.args(["serve", "--port", "0"]);
    base(&mut cmd, h);
    let mut child = Child(cmd.stdout(std::process::Stdio::piped()).spawn().unwrap());
    let mut out = std::io::BufReader::new(child.0.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let mut second = String::new();
    out.read_line(&mut second).unwrap();
    // Into a pipe the token is never printed, as in Python.
    assert!(second.starts_with("local only"), "{second}");
    for said in [&line, &second] {
        assert!(!said.contains("synthetic-rust-token"), "{said}");
    }
    let port = line
        .split("http://127.0.0.1:")
        .nth(1)
        .and_then(|rest| rest.split('/').next()?.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line:?}"));
    (child, port)
}

/// One GET with the stored token: the status line and the body.
fn get(port: u16, path: &str) -> (String, String) {
    let (head, body) = request(
        port,
        "GET",
        path,
        "X-Careerbrew-Token: synthetic-rust-token-0123456789\r\n",
    );
    (head.lines().next().unwrap().to_owned(), body)
}

fn request(port: u16, method: &str, path: &str, headers: &str) -> (String, String) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{headers}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.to_owned(), body.to_owned())
}

#[test]
fn native_session_cookies_do_not_authorize_other_api_routes() {
    let h = rust_home(
        "rust28a-session-cookie",
        vec![
            ("settings.yaml", "web_server: native\n"),
            PLAIN,
            NATIVE_TOKEN,
        ],
    );
    let (_child, port) = serve_rust(&h);
    const TOKEN: &str = "synthetic-rust-token-0123456789";
    let (headers, body) = request(
        port,
        "POST",
        "/api/session",
        &format!(
            "X-Careerbrew-Token: {TOKEN}\r\nSec-Fetch-Site: same-origin\r\nContent-Length: 0\r\n"
        ),
    );
    assert_eq!(headers.split_whitespace().nth(1), Some("200"));
    assert!(!body.contains(TOKEN));
    let cookie = headers
        .lines()
        .filter_map(|line| line.split_once(": "))
        .find(|(name, _)| name.eq_ignore_ascii_case("Set-Cookie"))
        .map(|(_, value)| value)
        .expect("sign-in returns a cookie");
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let value = cookie.split(';').next().unwrap();

    for (path, site, status, sees_token) in [
        // #3064: the cookie alone lacks the origin proof.
        ("/api/session", "same-origin", "401", false),
        ("/api/session", "cross-site", "403", false),
        ("/api/week", "same-origin", "401", false),
    ] {
        let (headers, body) = request(
            port,
            "GET",
            path,
            &format!("Cookie: {value}\r\nSec-Fetch-Site: {site}\r\n"),
        );
        assert_eq!(
            headers.split_whitespace().nth(1),
            Some(status),
            "{path} {site}"
        );
        assert_eq!(body.contains(TOKEN), sees_token, "{path} {site}");
    }
}

/// The Rust server needs no interpreter to start or to show Today and Week. A
/// form only Python reads says so. It ends as Python's server does: 0 on Ctrl-C, the signal on SIGTERM.
#[test]
fn the_rust_server_runs_with_no_python() {
    use std::os::unix::process::ExitStatusExt;
    let h = rust_home(
        "rust28a-serve-rust",
        vec![
            ("settings.yaml", "web_server: native\n"),
            PLAIN,
            NATIVE_TOKEN,
        ],
    );
    for (signal, want) in [("-INT", (Some(0), None)), ("-TERM", (None, Some(15)))] {
        let (mut child, port) = serve_rust(&h);
        let (status, body) = get(port, "/api/ping");
        assert!(status.contains("200"), "{status}");
        assert!(body.contains("\"ok\": true"), "{body}");
        assert!(!body.contains("\"off\""), "a warmer runs: {body}");
        for path in ["/api/today", "/api/week"] {
            let (status, body) = get(port, path);
            assert!(status.contains("200"), "{path}: {status} {body}");
        }
        // Python's own answer, with no Python (#2088).
        let (status, body) = get(port, "/api/week?days=x");
        assert!(status.contains("400"), "{status}");
        assert!(body.contains("invalid literal for int()"), "{body}");
        // Python's `int` reads digits outside ASCII, and so does native.
        let (status, body) = get(port, "/api/week?days=%D9%A3");
        assert!(status.contains("200"), "{status} {body}");
        let pid = child.0.id().to_string();
        assert!(Command::new("/bin/kill")
            .args([signal, &pid])
            .status()
            .unwrap()
            .success());
        let done = child.0.wait().unwrap();
        assert_eq!((done.code(), done.signal()), want, "{signal}");
    }
}

/// A `web.json` left by a server that ended does not stop the next start.
#[test]
fn open_starts_the_rust_server_over_an_old_pid() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let old = Box::leak(format!("{{\"pid\":999999,\"port\":{port}}}").into_boxed_str());
    let h = rust_home(
        "rust28a-old-pid",
        vec![
            ("settings.yaml", &*setting),
            PLAIN,
            NATIVE_TOKEN,
            ("day/web.json", &*old),
        ],
    );
    let browser = fake_browser(&h.home);
    // Stops the started server, also when a check below fails.
    let _server = RustServer(h.data.clone(), port);
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    let pid = tracked_pid(&h.data);
    assert!(!pid.is_empty() && pid != "999999", "{pid}");
    // The command line Python's `is_careerbrew_server` must know as ours.
    let seen = command_line(&pid);
    assert!(seen.contains("careerbrew-native serve --port"), "{seen}");
    assert!(get(port, "/api/ping").0.contains("200"));
    assert_eq!(run(&h, &browser, &["open"], true).code, Some(0));
    assert_eq!(tracked_pid(&h.data), pid);
}

/// Only the Rust server exists (#1952). A saved `python` setting or a team
/// plugin keeps the running one. A server saved with no kind, as before #1499,
/// is named, stopped and replaced.
#[test]
fn open_does_not_reuse_the_server_the_setting_no_longer_names() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\n").into_boxed_str());
    let mut h = rust_home(
        "rust28a-switch",
        vec![("settings.yaml", &*setting), PLAIN, NATIVE_TOKEN],
    );
    // `lsof` names the server that holds the port.
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    assert_eq!(run(&h, &browser, &["open"], true).code, Some(0));
    let pid = tracked_pid(&h.data);
    let state = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
    assert!(state.contains("\"kind\": \"native\""), "{state}");
    let kept = |case: &str| {
        for args in [&["open"][..], &["notify", "open"]] {
            let out = run(&h, &browser, args, true);
            assert_eq!(out.code, Some(0), "{case} {args:?}: {}", out.stdout);
            assert_eq!(tracked_pid(&h.data), pid, "{case}");
        }
    };
    std::fs::write(
        h.data.join("settings.yaml"),
        format!("serve_port: {port}\nweb_server: python\n"),
    )
    .unwrap();
    kept("saved python");
    let plugin = h.data.join("plugins/example-plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        h.data.join("plugins.lock.json"),
        r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
    )
    .unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\n",
    )
    .unwrap();
    std::fs::write(plugin.join("teams.yaml"), "team-a: {}\n").unwrap();
    kept("team plugin");

    let web = h.data.join("day/web.json");
    let mut old: serde_json::Value = serde_json::from_str(&state).unwrap();
    assert!(old.as_object_mut().unwrap().remove("kind").is_some());
    std::fs::write(&web, old.to_string()).unwrap();
    let mut cmd = Command::new(BIN);
    cmd.arg("open");
    base(&mut cmd, &h);
    let out = cmd.env("BROWSER", &browser.0).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(
        said.contains(&format!(
            "stopped the web server an older careerbrew started (pid {pid}, port {port})"
        )),
        "{said}"
    );
    assert_ne!(tracked_pid(&h.data), pid);
}

/// A team home starts the Rust server too (#1952).
#[test]
fn open_with_team_defaults_starts_the_rust_server() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let h = rust_home(
        "rust28a-team",
        vec![
            ("settings.yaml", &*setting),
            PLAIN,
            NATIVE_TOKEN,
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
            ),
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            ("plugins/example-plugin/teams.yaml", "team-a: {}\n"),
        ],
    );
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let first = run(&h, &browser, &["open"], true);
    assert_eq!(first.code, Some(0), "{}", first.stdout);
    let pid = tracked_pid(&h.data);
    let seen = command_line(&pid);
    assert!(seen.contains("careerbrew-native serve --port"), "{seen}");
    // The native view reads the team defaults, so it needs no interpreter (#1979).
    let (status, body) = get(port, "/api/week");
    assert!(status.contains("200"), "{status} {body}");
    assert!(get(port, "/api/ping").0.contains("200"));
    assert_eq!(run(&h, &browser, &["open"], true).code, Some(0));
    assert_eq!(tracked_pid(&h.data), pid);
}

/// `open --view` prints the view through `say`, which redacts the terms.
#[test]
fn open_redacts_the_view_it_names() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let h = rust_home(
        "rust28a-redact",
        vec![
            ("settings.yaml", &*setting),
            PLAIN,
            NATIVE_TOKEN,
            ("sensitive-terms.txt", "cinderholt\n"),
        ],
    );
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let out = run(&h, &browser, &["open", "--view", "cinderholt"], true);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    assert!(out.stdout.contains("#/[REDACTED]"), "{}", out.stdout);
    assert!(!out.stdout.contains("cinderholt"), "{}", out.stdout);
}

/// A port another program holds: Python's message, no token and no stop.
#[test]
fn open_refuses_a_busy_port_for_the_rust_server() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let mut h = rust_home("rust28a-busy", vec![("settings.yaml", &*setting), PLAIN]);
    let pid = format!(
        "pid {} uses it and is not a careerbrew server",
        std::process::id()
    );
    let browser = fake_browser(&h.home);
    // With `lsof` to name the holder, then without it: the bind sees it too.
    let cases = [
        ("/usr/bin:/bin:/usr/sbin".to_owned(), pid.as_str()),
        ("/nonexistent".to_owned(), "did not start on port"),
    ];
    for (path, said) in cases {
        with_env(&mut h, "PATH", &path);
        let out = run(&h, &browser, &["open"], true);
        assert_eq!(out.code, Some(2), "{}", out.stdout);
        assert!(
            out.stdout.starts_with("error: the web app "),
            "{}",
            out.stdout
        );
        assert!(out.stdout.contains(said), "{}", out.stdout);
        assert!(out.links.is_empty());
        assert!(!h.data.join("day/web-token.json").exists());
        assert!(!h.data.join("day/web.json").exists());
    }
    // `rust_home` names a checkout this program was not built from.
    let out = observe(&h, &["start", "--no-watch", "--no-refresh"], &Side::Native);
    assert_eq!(out.code, Some(2), "{}", out.stdout);
    assert!(
        out.stdout.contains("built from another checkout"),
        "{}",
        out.stdout
    );
}

/// Holds the port and gives every request one fixed answer. `tail` ends its
/// command line. Perl: replay allows no Python process.
const HOLDER: &str = r#"
use IO::Socket::INET;
my $port = shift;
my $s = IO::Socket::INET->new(
    LocalAddr => "127.0.0.1", LocalPort => $port, Listen => 5, ReuseAddr => 1
) or die;
if (!$port) {
    $| = 1;
    print $s->sockport, "\n";
}
my $answer = shift;
$answer =~ s/\|/\r\n/g;
while (my $c = $s->accept) {
    sysread($c, my $request, 4096);
    print $c "HTTP/1.1 $answer";
    close $c;
}
"#;

/// Both checks must pass before a stop: a careerbrew command line alone and
/// careerbrew's ping answer alone each leave the program running.
#[test]
fn open_stops_nothing_that_only_looks_half_like_careerbrew() {
    let ok = "200 OK|Connection: close||hello";
    let refusal = "401 Unauthorized|Connection: close||missing or wrong token";
    let cases: [(&str, &str, &[&str]); 2] = [
        ("rust28a-half-command", ok, &["careerbrew", "serve"]),
        ("rust28a-half-answer", refusal, &[]),
    ];
    for (id, answer, tail) in cases {
        let port = free_port();
        let setting =
            Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
        let mut holder = Child(
            Command::new("/usr/bin/perl")
                .args(["-e", HOLDER, &port.to_string(), answer])
                .args(tail)
                .spawn()
                .unwrap(),
        );
        for _ in 0..100 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let mut h = rust_home(id, vec![("settings.yaml", &*setting), PLAIN]);
        with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
        let browser = fake_browser(&h.home);
        let out = run(&h, &browser, &["open"], true);
        assert_eq!(out.code, Some(2), "{id}: {}", out.stdout);
        assert!(
            out.stdout.contains("is not a careerbrew server"),
            "{id}: {}",
            out.stdout
        );
        assert!(
            holder.0.try_wait().unwrap().is_none(),
            "{id}: it was stopped"
        );
        assert!(!h.data.join("day/web-token.json").exists(), "{id}");
    }
}

/// Another user's careerbrew server passes both checks above and is still left
/// running (#1796). A second user needs root, so a stand-in `lsof` lists the
/// holder for the port and not for this user.
#[test]
fn open_stops_no_server_of_another_user() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let mut h = rust_home(
        "rust28a-other-user",
        vec![("settings.yaml", &*setting), PLAIN],
    );
    let refusal = "401 Unauthorized|Connection: close||missing or wrong token";
    let mut holder = Child(
        Command::new("/usr/bin/perl")
            .args(["-e", HOLDER, &port.to_string(), refusal])
            .args(["careerbrew", "serve"])
            .spawn()
            .unwrap(),
    );
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let lsof = h.home.join("lsof");
    std::fs::write(
        &lsof,
        format!(
            "#!/bin/sh\ncase \" $* \" in *\" -a -u \"*) exit 1 ;; esac\necho {}\n",
            holder.0.id()
        ),
    )
    .unwrap();
    let done = Command::new("/bin/chmod")
        .arg("+x")
        .arg(&lsof)
        .output()
        .unwrap();
    assert!(done.status.success());
    let path = format!("{}:/usr/bin:/bin:/usr/sbin", h.home.display());
    with_env(&mut h, "PATH", &path);
    let browser = fake_browser(&h.home);
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(2), "{}", out.stdout);
    let said = format!("pid {} uses it", holder.0.id());
    assert!(out.stdout.contains(&said), "{}", out.stdout);
    assert!(holder.0.try_wait().unwrap().is_none(), "it was stopped");
    assert!(!h.data.join("day/web-token.json").exists());
}

/// A careerbrew server that nothing tracks is stopped and replaced (#118).
#[test]
fn open_replaces_an_untracked_careerbrew_server() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let files = vec![("settings.yaml", &*setting), PLAIN, NATIVE_TOKEN];
    // Its own data folder, as a server left by a test run has.
    let other = rust_home("rust28a-untracked-other", files.clone());
    let mut left = Command::new(BIN);
    left.args(["serve", "--port", &port.to_string()]);
    base(&mut left, &other);
    let mut left = Child(left.stdout(std::process::Stdio::null()).spawn().unwrap());
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let mut h = rust_home("rust28a-untracked", files);
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    // The server closes this connection first, so it stays in TIME_WAIT.
    let (status, _) = get(port, "/api/ping");
    assert!(status.contains("200"), "{status}");
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    assert!(left.0.try_wait().unwrap().is_some(), "the old server runs");
    assert_eq!(out.links.len(), 1);
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    assert_eq!(events.matches("\"web.untracked\"").count(), 1, "{events}");
}

/// A tracked server that leaves the first ping unanswered keeps its place, as
/// in Python: the start asks again and waits longer.
#[test]
fn open_waits_for_a_slow_tracked_server() {
    let port = free_port();
    let h = upgrade_home("rust28a-slow", port);
    let browser = fake_browser(&h.home);
    let mut cmd = Command::new(server::launcher(&h));
    base(&mut cmd, &h);
    cmd.args(["serve", "--port", &port.to_string()])
        .env("STEP_SLOW_SERVER", "1");
    let slow = Child(cmd.spawn().unwrap());
    let state = save_server(
        &h,
        slow.0.id(),
        port,
        &format!(r#""build":"{}", "#, this_build()),
    );
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    assert_eq!(out.links.len(), 1);
    assert_eq!(
        std::fs::read_to_string(h.data.join("day/web.json")).unwrap(),
        state
    );
    // Before the start: the unanswered ping and the longer one. Under the
    // lock: one more.
    assert_eq!(lines(&h.data.join("pings")).len(), 3);
}

#[cfg(target_os = "linux")]
#[test]
fn open_starts_and_reuses_the_server_without_lsof() {
    use careerbrew_cli::steps::rust28a::proc_listener;
    let port = free_port();
    let mut h = start_home("rust28a-proc", port);
    with_env(&mut h, "PATH", "/nonexistent");
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let open = || {
        let out = run(&h, &browser, &["open"], true);
        assert_eq!(out.code, Some(0), "{}", out.stdout);
        assert_eq!(out.links.len(), 1);
        tracked_pid(&h.data).parse::<i64>().unwrap()
    };
    let pid = open();
    assert!(proc_listener(port, pid));
    assert!(!proc_listener(port, i64::from(std::process::id())));
    assert_eq!(open(), pid);
}

/// Intentional difference from Python (#3064). An unrelated listener never
/// receives the stored request value, even when its pid matches the record.
#[test]
fn open_and_start_keep_the_token_from_an_unverified_listener() {
    for args in [&["open"][..], &["start", "--no-watch", "--no-refresh"][..]] {
        let port = free_port();
        let mut h = upgrade_home("rust28a-unverified", port);
        h.env.retain(|(key, _)| key != "CAREERBREW_NATIVE_REPO");
        let browser = fake_browser(&h.home);
        let mut cmd = Command::new(server::launcher(&h));
        base(&mut cmd, &h);
        cmd.args(["serve", "--port", &port.to_string()])
            .env("STEP_RECORD_REQUEST", "1");
        let mut other = Child(cmd.spawn().unwrap());
        save_server(
            &h,
            other.0.id(),
            port,
            &format!(r#""build":"{}", "#, this_build()),
        );
        let out = run(&h, &browser, args, true);
        assert!(!h.data.join("received-token").exists(), "{}", args[0]);
        assert!(out.links.is_empty());
        assert!(other.0.try_wait().unwrap().is_none());
    }
}

/// A tracked server that never answers is stopped and replaced.
#[test]
fn open_replaces_a_tracked_server_that_stops_answering() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let files = vec![("settings.yaml", &*setting), PLAIN, NATIVE_TOKEN];
    let mut h = rust_home("rust28a-hung", files);
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    let mut hung = Command::new(BIN);
    hung.args(["serve", "--port", &port.to_string()]);
    base(&mut hung, &h);
    let mut hung = Child(hung.stdout(std::process::Stdio::null()).spawn().unwrap());
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let pid = hung.0.id();
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(
        h.data.join("day/web.json"),
        format!("{{\"pid\": {pid}, \"port\": {port}}}"),
    )
    .unwrap();
    // Stopped, it still holds the port and answers nothing.
    let stopped = Command::new("/bin/kill")
        .args(["-STOP", &pid.to_string()])
        .status()
        .unwrap();
    assert!(stopped.success());
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    assert!(hung.0.try_wait().unwrap().is_some(), "the hung server runs");
    assert_eq!(out.links.len(), 1);
}

#[test]
fn serve_rejects_an_out_of_range_port_before_starting() {
    let h = rust_home("rust28a-invalid-port", vec![PLAIN]);
    let mut cmd = Command::new(BIN);
    cmd.args(["serve", "--port", "65536"]);
    base(&mut cmd, &h);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "error: use a port from 0 through 65535\n"
    );
    assert!(!h.data.join("day/web-token.json").exists());
}

/// A foreground `serve` on a taken port names the port. No token is written.
#[test]
fn serve_on_a_busy_port_says_so() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port().to_string();
    let h = rust_home("rust28a-busy-serve", vec![PLAIN]);
    let mut cmd = Command::new(BIN);
    cmd.args(["serve", "--port", &port]);
    base(&mut cmd, &h);
    let out = cmd.output().unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(said.starts_with(&format!("port {port} is taken")), "{said}");
    assert!(!h.data.join("day/web-token.json").exists());
}

/// No built web app and no interpreter: Python's words, not an empty page.
#[test]
fn serve_names_a_web_app_that_is_not_built() {
    let mut h = rust_home(
        "rust28a-unbuilt",
        vec![("settings.yaml", "web_server: native\n"), PLAIN],
    );
    let empty = h._dir.path().join("empty-checkout");
    std::fs::create_dir_all(&empty).unwrap();
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", empty.to_str().unwrap());
    let mut cmd = Command::new(BIN);
    cmd.args(["serve", "--port", "0"]);
    base(&mut cmd, &h);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "web app not built: cd web && npm ci && npm run build\n"
    );
}

/// The pid `day/web.json` tracks, or empty.
fn tracked_pid(data: &Path) -> String {
    let text = std::fs::read_to_string(data.join("day/web.json")).unwrap_or_default();
    text.split("\"pid\":")
        .nth(1)
        .map(|rest| {
            rest.trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .unwrap_or_default()
}

/// Stops the tracked server and waits until nothing answers on `port`, so
/// the next run finds a stale `day/web.json` and must start a new server.
fn stop_tracked(data: &Path, port: u16) {
    let pid = tracked_pid(data);
    assert!(!pid.is_empty(), "a tracked server");
    let _ = Command::new("/bin/kill").arg(&pid).output();
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("the server on {port} did not stop");
}

/// The usual run: a stored token and a stale `day/web.json` (the server
/// ended). Both sides start a new server, track it, and open the same link.
/// A test child serves the health endpoint. The command's
/// own handling and the server start need no interpreter.
#[test]
fn open_and_notify_open_start_the_web_app_when_it_is_not_running() {
    let port_n = free_port();
    let setting = Box::leak(format!("serve_port: {port_n}\ntimezone: Etc/UTC\n").into_boxed_str());
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(vec![("settings.yaml", &*setting), PLAIN].into_boxed_slice());
    let mut h = prepare_setup(&Setup {
        id: "rust28a-start",
        cli: &[],
        files,
    });
    h.aliases
        .push((format!("serve_port: {port_n}"), "serve_port: <port>"));
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    stub_front(&mut h);
    let browser = fake_browser(&h.home);
    let _server = Server::of(&h);
    // Start once to establish a token and a tracked server.
    let first = first_run(&h, &browser);
    assert_eq!(first.code, Some(0), "first: {}", first.stdout);

    for (args, label) in [
        (vec!["open"], "open"),
        (vec!["open", "--view", "week"], "open --view"),
        (vec!["notify", "open"], "notify.open"),
    ] {
        stop_tracked(&h.data, port_n);
        let want = reference(&h, &browser, &args);
        if oracle::recording() {
            stop_tracked(&h.data, port_n);
        }
        let links_before = lines(&browser.1).len();
        let mut cmd = Command::new(BIN);
        cmd.args(&args);
        base(&mut cmd, &h);
        let out = cmd
            .env("BROWSER", &browser.0)
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .output()
            .unwrap();
        let links = lines(&browser.1)[links_before..].to_vec();
        assert_eq!(out.status.code(), want.code, "{label}: exit code");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            want.stdout,
            "{label}: stdout"
        );
        assert_eq!(links, want.links, "{label}: browser links");
        assert_eq!(links.len(), 1, "{label}: one link");
        assert!(!tracked_pid(&h.data).is_empty(), "{label}: tracked");
        assert!(
            std::net::TcpStream::connect(("127.0.0.1", port_n)).is_ok(),
            "{label}: the started server answers"
        );
    }
}

/// The server of the stand-in: it answers every request on the port that is
/// its last argument, as a running Python server answers a ping.
const STAND_IN: &str = r#"use strict;
use IO::Socket::INET;
my $server = IO::Socket::INET->new(
    LocalAddr => '127.0.0.1', LocalPort => $ARGV[-1], Listen => 16, ReuseAddr => 1
) or die "bind: $!";
$SIG{PIPE} = 'IGNORE';
alarm 60;
while (my $client = $server->accept) {
    while (defined(my $line = <$client>)) { last if $line =~ /^\r?\n$/ }
    print $client "HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";
    close $client;
}
"#;

/// A Python server as an older version started and saved it, and its
/// `day/web.json`. Its command line holds what Python's holds
/// (`python3 … -m careerbrew serve --port N`). Perl serves, because a replay
/// run refuses a live Python.
fn older_python_server(h: &Home, port: u16) -> Child {
    use std::os::unix::process::CommandExt;
    let script = h._dir.path().join("python-stand-in.pl");
    std::fs::write(&script, STAND_IN).unwrap();
    let mut cmd = Command::new("/usr/bin/perl");
    cmd.arg0("/usr/bin/python3").arg(&script);
    cmd.args(["-m", "careerbrew", "serve", "--port", &port.to_string()]);
    base(&mut cmd, h);
    cmd.stdout(std::process::Stdio::null());
    let child = Child(cmd.spawn().unwrap());
    for _ in 0..200 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(
        h.data.join("day/web.json"),
        format!(
            "{{\"pid\": {}, \"port\": {port}, \"kind\": \"python\"}}",
            child.0.id()
        ),
    )
    .unwrap();
    child
}

/// The upgrade: the older Python server is named, stopped and replaced.
#[test]
fn open_replaces_a_tracked_python_server_with_the_rust_one() {
    // Scheduled commands can have a PATH without /usr/sbin.
    replace_tracked_python_server("/usr/bin:/bin", &["open"]);
}

#[test]
fn start_replaces_a_tracked_python_server_after_upgrade() {
    replace_tracked_python_server("/usr/bin:/bin", &["start", "--no-watch", "--no-refresh"]);
}

#[cfg(target_os = "linux")]
#[test]
fn open_replaces_the_tracked_python_server_without_lsof() {
    replace_tracked_python_server("/nonexistent", &["open"]);
}

fn replace_tracked_python_server(path: &str, args: &[&str]) {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: python\n").into_boxed_str());
    let mut h = rust_home(
        "rust28a-replace",
        vec![("settings.yaml", &*setting), PLAIN, NATIVE_TOKEN],
    );
    with_env(&mut h, "PATH", path);
    let browser = fake_browser(&h.home);
    let mut old = older_python_server(&h, port);
    let _rust = RustServer(h.data.clone(), port);
    let mut cmd = Command::new(BIN);
    cmd.args(args);
    base(&mut cmd, &h);
    if args[0] == "start" {
        // Start needs the actual build root. Only the web pages are synthetic.
        cmd.env_remove("CAREERBREW_NATIVE_REPO").env(
            "CAREERBREW_WEB_DIST",
            h._dir.path().join("fixture-checkout/web/dist"),
        );
    }
    let out = cmd.env("BROWSER", &browser.0).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(
        said.contains(&format!(
            "stopped the Python web server (pid {}, port {port})",
            old.0.id()
        )),
        "{said}"
    );
    assert!(old.0.try_wait().unwrap().is_some(), "the old server runs");
    let new = tracked_pid(&h.data);
    let seen = command_line(&new);
    assert!(seen.contains("careerbrew-native serve --port"), "{seen}");
    let state = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
    assert!(state.contains("\"kind\": \"native\""), "{state}");
    assert!(get(port, "/api/ping").0.contains("200"));
}

/// `notify open <id>` marks the notification read, records `notify.act` and
/// opens its own view, as `careerbrew.cli` does for a pop-up click. An id the
/// store does not hold writes nothing and hands over.
#[test]
fn notify_open_with_an_id_marks_it_read_and_opens_its_view() {
    const TOKEN: &str = "synthetic-open-token-0123456789";
    let port = free_port();
    let settings = Box::leak(format!("serve_port: {port}\ntimezone: Etc/UTC\n").into_boxed_str());
    let files: &'static [(&'static str, &'static str)] = Box::leak(
        vec![
            ("settings.yaml", &*settings),
            PLAIN,
            (
                "day/web-token.json",
                r#"{"token":"synthetic-open-token-0123456789","created":"2026-11-20T09:00:00+00:00"}"#,
            ),
            (
                "day/notifications.json",
                r#"{"items":[{"id":"n1","status":"new","kind":"mention"}],"popups":[]}"#,
            ),
        ]
        .into_boxed_slice(),
    );
    let mut h = prepare_setup(&Setup {
        id: "native-notify-open-id",
        cli: &[],
        files,
    });
    stub_front(&mut h);
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    let _server = Server::of(&h);
    let state = h.data.join("day/notifications.json");
    let before = std::fs::read(&state).unwrap();

    says(&h, &["notify", "open", "n2"], "no notification n2");
    assert_eq!(std::fs::read(&state).unwrap(), before);

    // Made here: the refusal check above restores the home folder.
    let browser = fake_browser(&h.home);
    let got = run(&h, &browser, &["notify", "open", "n1"], true);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    assert_eq!(
        got.stdout,
        "opened the web app in your browser: #/notifications/n1\n"
    );
    assert_eq!(
        got.links,
        [format!(
            "http://127.0.0.1:{port}/#/notifications/n1&token={TOKEN}"
        )]
    );
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
    assert_eq!(stored["items"][0]["status"], "read");
    assert_eq!(stored["items"][0]["acted_at"], "2026-11-20T10:00:00+00:00");
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    assert_eq!(events.matches("\"notify.act\"").count(), 1);
}

/// The printed id goes through `say`; the link keeps it.
#[test]
fn notify_open_redacts_the_id_it_prints() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let h = rust_home(
        "rust28a-notify-redact",
        vec![
            ("settings.yaml", &*setting),
            PLAIN,
            NATIVE_TOKEN,
            ("sensitive-terms.txt", "cinderholt\n"),
            (
                "day/notifications.json",
                r#"{"items":[{"id":"cinderholt","status":"new","kind":"mention"}],"popups":[]}"#,
            ),
        ],
    );
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let out = run(&h, &browser, &["notify", "open", "cinderholt"], true);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    assert_eq!(
        out.stdout,
        "opened the web app in your browser: #/notifications/[REDACTED]\n"
    );
    assert!(
        out.links[0].contains("#/notifications/cinderholt&"),
        "{:?}",
        out.links
    );
}

/// `BROWSER` with arguments and `%s`, as Python's `webbrowser` reads it: a `#`
/// is text, not a comment (#1796).
#[test]
fn open_runs_a_browser_command_with_arguments() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let h = rust_home(
        "rust28a-browser-args",
        vec![("settings.yaml", &*setting), PLAIN, NATIVE_TOKEN],
    );
    let (bin, log) = fake_browser(&h.home);
    std::fs::write(
        &bin,
        format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n", log.display()),
    )
    .unwrap();
    let _server = RustServer(h.data.clone(), port);
    let mut cmd = Command::new(BIN);
    cmd.arg("open");
    base(&mut cmd, &h);
    let out = cmd
        .env(
            "BROWSER",
            format!("{} -P #work --new-tab %s", bin.display()),
        )
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let links = lines(&log);
    assert_eq!(links.len(), 1, "{links:?}");
    let start = format!("-P #work --new-tab http://127.0.0.1:{port}/#/today&token=");
    assert!(links[0].starts_with(&start), "{links:?}");
}

/// A web front that ends during its start: the native command starts it once,
/// marks the notification read as Python does, and ends with the error.
#[test]
fn notify_open_starts_once_when_the_front_stops_during_its_start() {
    use std::os::unix::fs::PermissionsExt;
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let mut h = rust_home(
        "rust28a-front-stops",
        vec![
            ("settings.yaml", &*setting),
            PLAIN,
            NATIVE_TOKEN,
            (
                "day/notifications.json",
                r#"{"items":[{"id":"n1","status":"new","kind":"mention"}],"popups":[]}"#,
            ),
        ],
    );
    let starts = h._dir.path().join("front-starts");
    let front = h._dir.path().join("front");
    std::fs::write(
        &front,
        format!("#!/bin/sh\necho start >> '{}'\nexit 3\n", starts.display()),
    )
    .unwrap();
    std::fs::set_permissions(&front, std::fs::Permissions::from_mode(0o755)).unwrap();
    let child = server::launcher(&h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", child.to_str().unwrap());
    with_env(&mut h, "CAREERBREW_WEB_BIN", front.to_str().unwrap());
    let browser = fake_browser(&h.home);
    let got = run(&h, &browser, &["notify", "open", "n1"], true);
    assert_eq!(got.code, Some(2), "{}", got.stdout);
    assert!(
        got.stdout
            .starts_with("error: the web app did not start on port "),
        "{}",
        got.stdout
    );
    assert!(got.links.is_empty());
    assert_eq!(lines(&starts).len(), 1);
    let stored: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(h.data.join("day/notifications.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(stored["items"][0]["status"], "read");
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap_or_default();
    assert_eq!(events.matches("\"notify.act\"").count(), 1, "{events}");
}

/// A tracked server that listens and never answers, with an expired token: with
/// no web program the command says so before the renewal; with one it ends
/// with an error, never a hand-over after the write.
#[test]
fn open_never_hands_over_after_it_renews_the_token() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let old = r#"{"token":"synthetic-old-token-0123456789","created":"2026-01-01T09:00:00+00:00"}"#;
    for (id, launcher) in [("rust28a-hung-none", false), ("rust28a-hung-some", true)] {
        let mut h = rust_home(id, vec![("settings.yaml", &*setting), PLAIN]);
        with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
        if !launcher {
            with_env(&mut h, "CAREERBREW_WEB_BIN", "/nonexistent/front");
        }
        let browser = fake_browser(&h.home);
        let file = h.data.join("day/web-token.json");
        std::fs::create_dir_all(h.data.join("day")).unwrap();
        std::fs::write(&file, old).unwrap();
        std::fs::write(
            h.data.join("day/web.json"),
            format!(
                "{{\"kind\": \"native\", \"pid\": {}, \"port\": {port}}}",
                std::process::id()
            ),
        )
        .unwrap();
        let out = run(&h, &browser, &["open"], true);
        assert!(out.links.is_empty());
        let renewed = std::fs::read_to_string(&file).unwrap() != old;
        if launcher {
            assert_eq!(out.code, Some(2), "{}", out.stdout);
            assert!(
                out.stdout.starts_with("error: the web app "),
                "{}",
                out.stdout
            );
            assert!(renewed);
        } else {
            assert_eq!(out.code, Some(2), "{}", out.stdout);
            assert!(
                out.stdout
                    .starts_with("error: No web server can start here"),
                "{}",
                out.stdout
            );
            assert!(!renewed);
        }
    }
}

/// A token past `web_token_max_days` is renewed as `server._token` does, with
/// With no running server and no web program, the hand-over comes before the
/// renewal.
#[test]
fn open_keeps_an_expired_token_when_no_server_can_start() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let mut h = rust_home(
        "rust28a-renew-none",
        vec![("settings.yaml", &*setting), PLAIN],
    );
    with_env(&mut h, "CAREERBREW_WEB_BIN", "/nonexistent/front");
    let browser = fake_browser(&h.home);
    let file = h.data.join("day/web-token.json");
    let old = r#"{"token":"synthetic-old-token-0123456789","created":"2026-01-01T09:00:00+00:00"}"#;
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(&file, old).unwrap();
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(2), "{}", out.stdout);
    assert!(
        out.stdout
            .starts_with("error: No web server can start here"),
        "{}",
        out.stdout
    );
    assert!(out.links.is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), old);
    // A tracked server with no token is not a hand-over either: a start would
    // give it one, so what stops it is the server that cannot start.
    std::fs::remove_file(&file).unwrap();
    std::fs::write(h.data.join("day/web.json"), r#"{"port":1,"pid":1}"#).unwrap();
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(2), "{}", out.stdout);
    assert!(
        out.stdout
            .starts_with("error: No web server can start here"),
        "{}",
        out.stdout
    );
    assert!(!file.exists());
}

/// A saved `web_server: python` is ignored: the Rust server serves with no
/// interpreter (#1952).
#[test]
fn serve_ignores_a_saved_python_setting() {
    let h = rust_home(
        "rust28a-no-interpreter",
        vec![
            ("settings.yaml", "web_server: python\n"),
            PLAIN,
            NATIVE_TOKEN,
        ],
    );
    let (_child, port) = serve_rust(&h);
    assert!(get(port, "/api/ping").0.contains("200"));
}

/// and without a running server, and the link carries the new one.
#[test]
fn open_renews_an_expired_token() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\nweb_server: native\n").into_boxed_str());
    let h = rust_home("rust28a-renew", vec![("settings.yaml", &*setting), PLAIN]);
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let file = h.data.join("day/web-token.json");
    let old = r#"{"token":"synthetic-old-token-0123456789","created":"2026-01-01T09:00:00+00:00"}"#;
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    let mut pid = String::new();
    // First with no server, then over the running one.
    for round in 1..=2 {
        std::fs::write(&file, old).unwrap();
        let out = run(&h, &browser, &["open"], true);
        assert_eq!(out.code, Some(0), "{round}: {}", out.stdout);
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let token = saved["token"].as_str().unwrap();
        assert_ne!(token, "synthetic-old-token-0123456789");
        assert!(saved["created"]
            .as_str()
            .unwrap()
            .starts_with("2026-11-20T"));
        assert!(out.links[0].ends_with(&format!("token={token}")), "{round}");
        if round == 2 {
            assert_eq!(tracked_pid(&h.data), pid);
        }
        pid = tracked_pid(&h.data);
    }
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    let renewed = events
        .lines()
        .filter(|row| row.contains("\"web.token\"") && row.contains("\"age\""))
        .count();
    assert_eq!(renewed, 2, "{events}");
}

/// `start` from a program another checkout built says so and writes nothing.
#[test]
fn start_names_a_program_from_another_checkout() {
    let mut h = rust_home("rust28a-other-checkout", vec![PLAIN]);
    let other = h._dir.path().join("other-checkout");
    std::fs::create_dir_all(&other).unwrap();
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", other.to_str().unwrap());
    let out = observe(&h, &["start", "--no-watch"], &Side::Native);
    assert_eq!(out.code, Some(2), "{}", out.stdout);
    assert!(
        out.stdout
            .starts_with("error: This `careerbrew` program was built from another checkout"),
        "{}",
        out.stdout
    );
    assert!(!h.data.join("profile.yaml").exists());
}

/// An expired token and a new port do not stop the switch to the Rust server.
#[test]
fn open_replaces_the_python_server_after_the_token_expired_and_the_port_moved() {
    let port = free_port();
    let setting = Box::leak(format!("serve_port: {port}\ntimezone: Etc/UTC\n").into_boxed_str());
    let mut h = rust_home(
        "rust28a-replace-expired",
        vec![("settings.yaml", &*setting), PLAIN, NATIVE_TOKEN],
    );
    // `lsof` names the server that holds the port.
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    let browser = fake_browser(&h.home);
    let _python = older_python_server(&h, port);
    let moved = free_port();
    let _rust = RustServer(h.data.clone(), moved);
    let old = tracked_pid(&h.data);

    std::fs::write(
        h.data.join("settings.yaml"),
        format!("serve_port: {moved}\ntimezone: Etc/UTC\nweb_server: native\n"),
    )
    .unwrap();
    let path = h.data.join("day/web-token.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut token: serde_json::Value = serde_json::from_str(&text).unwrap();
    token["created"] = "2000-01-01T00:00:00+00:00".into();
    std::fs::write(&path, token.to_string()).unwrap();
    let again = run(&h, &browser, &["open"], true);
    assert_eq!(again.code, Some(0), "{}", again.stdout);
    let new = tracked_pid(&h.data);
    assert_ne!(new, old);
    let seen = command_line(&new);
    assert!(seen.contains("careerbrew-native serve --port"), "{seen}");
    assert!(std::net::TcpStream::connect(("127.0.0.1", moved)).is_ok());
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

/// A clicked **Open** on an alerter pop-up, through the detached presenter
/// (`notify check`) and the waiting check (`notify check --wait`). A web app
/// that cannot start gives one explanation with the retry command. A web app
/// that starts opens the view once. Both keep the notification and its click.
#[test]
fn a_clicked_open_reports_a_failed_web_launch_once() {
    const SETTINGS: &str = "timezone: Etc/UTC\nweb_server: native\nnotify_events: true\nnotify_backend: alerter\nnotify_quiet_hours: ''\nnotify_min_priority: 1\n";
    const INBOX: &str = r#"{"items":[{"id":"in-demo","type":"proposal","kind":"goal","status":"open","data":{"title":"Synthetic goal"}}]}"#;
    // A damaged web state: no start can read it.
    const DAMAGED: &str = "{";
    for (id, args, legacy, no_browser) in [
        ("open-fail-detached", &["notify", "check"][..], true, false),
        (
            "open-fail-wait",
            &["notify", "check", "--wait"][..],
            true,
            false,
        ),
        ("open-ok-detached", &["notify", "check"][..], false, false),
        (
            "open-ok-wait",
            &["notify", "check", "--wait"][..],
            false,
            false,
        ),
        ("open-blind-detached", &["notify", "check"][..], false, true),
        (
            "open-blind-wait",
            &["notify", "check", "--wait"][..],
            false,
            true,
        ),
    ] {
        let failed = legacy || no_browser;
        let port = free_port();
        let settings = Box::leak(format!("{SETTINGS}serve_port: {port}\n").into_boxed_str());
        let token = if legacy {
            ("day/web.json", DAMAGED)
        } else {
            NATIVE_TOKEN
        };
        let mut h = rust_home(
            id,
            vec![
                ("settings.yaml", &*settings),
                PLAIN,
                ("day/inbox.json", INBOX),
                token,
            ],
        );
        fake_tools(
            &mut h,
            &[(
                "alerter",
                "printf '%s\\n' \"$*\" >> \"$CAREERBREW_HOME/alerter.log\"\ncase \"$*\" in *-actions*) echo Open ;; esac",
            )],
        );
        let mut browser = fake_browser(&h.home);
        if no_browser {
            browser.0 = no_browser_here(&mut h);
        }
        let _server = RustServer(h.data.clone(), port);
        let got = run(&h, &browser, args, true);
        assert_eq!(got.code, Some(0), "{id}: {}", got.stdout);

        let log = h.data.join("alerter.log");
        let events_path = h.data.join("logs/events.jsonl");
        let want_popups = if failed { 2 } else { 1 };
        let done = || lines(&log).len() >= want_popups && (failed || !lines(&browser.1).is_empty());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !done() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // A second explanation or link would follow at once.
        std::thread::sleep(std::time::Duration::from_millis(300));

        let stored: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(h.data.join("day/notifications.json")).unwrap(),
        )
        .unwrap();
        let item = &stored["items"][0];
        assert_eq!(item["status"], "read", "{id}");
        let nid = item["id"].as_str().unwrap();
        let events = std::fs::read_to_string(&events_path).unwrap();
        assert_eq!(
            events.matches("\"notify.act\"").count(),
            1,
            "{id}: {events}"
        );
        assert_eq!(
            events.matches("\"weblaunch\"").count(),
            usize::from(failed),
            "{id}: {events}"
        );
        let shown = lines(&log);
        assert_eq!(shown.len(), want_popups, "{id}: {shown:?}");
        let links = lines(&browser.1);
        if failed {
            assert!(links.is_empty(), "{id}: {links:?}");
            assert!(shown[1].contains("The web app did not open"), "{shown:?}");
            assert!(
                shown[1].ends_with(&format!("-group careerbrew-open-error-{nid}")),
                "{shown:?}"
            );
            assert!(
                shown[1].contains(&format!("careerbrew notify open {nid}")),
                "{shown:?}"
            );
            assert!(!shown[1].contains("-actions"), "{shown:?}");
            if legacy {
                // The retry says how to repair this state.
                let retry = run(&h, &browser, &["notify", "open", nid], true);
                assert_eq!(retry.code, Some(2), "{id}: {}", retry.stdout);
                let fix = format!("delete {} and", h.data.join("day/web.json").display());
                assert!(retry.stdout.contains(&fix), "{}", retry.stdout);
            }
        } else {
            assert_eq!(links.len(), 1, "{id}: {links:?}");
            assert!(
                links[0].contains(&format!("#/notifications/{nid}&")),
                "{id}: {links:?}"
            );
        }
    }
}

/// A browser that does not start, also not through the system opener.
fn no_browser_here(h: &mut Home) -> PathBuf {
    fake_tools(h, &[("open", "exit 1"), ("xdg-open", "exit 1")]);
    let bin = h.home.join("no-browser");
    std::fs::write(&bin, "#!/bin/sh\nexit 1\n").unwrap();
    let done = Command::new("/bin/chmod")
        .arg("+x")
        .arg(&bin)
        .status()
        .unwrap();
    assert!(done.success());
    bin
}

/// A terminal-notifier click runs `notify open <id>` with no terminal (#2002).
/// When the web app does not open, one pop-up says so. The same command from a
/// terminal keeps its text and exit code, and shows no pop-up.
#[test]
fn a_terminal_notifier_click_reports_a_failed_web_launch() {
    const SETTINGS: &str = "timezone: Etc/UTC\nweb_server: native\nnotify_events: true\nnotify_backend: terminal-notifier\nnotify_quiet_hours: ''\nnotify_min_priority: 1\n";
    const INBOX: &str = r#"{"items":[{"id":"in-demo","type":"proposal","kind":"goal","status":"open","data":{"title":"Synthetic goal"}}]}"#;
    for (id, damaged, no_browser, code) in [
        ("click-fail-state", true, false, 2),
        ("click-fail-browser", false, true, 1),
        ("click-ok", false, false, 0),
    ] {
        let port = free_port();
        let settings = Box::leak(format!("{SETTINGS}serve_port: {port}\n").into_boxed_str());
        let token = if damaged {
            ("day/web.json", "{")
        } else {
            NATIVE_TOKEN
        };
        let mut h = rust_home(
            id,
            vec![
                ("settings.yaml", &*settings),
                PLAIN,
                ("day/inbox.json", INBOX),
                token,
            ],
        );
        fake_tools(
            &mut h,
            &[(
                "terminal-notifier",
                "printf '%s\\n' \"$*\" >> \"$CAREERBREW_HOME/notifier.log\"",
            )],
        );
        let mut browser = fake_browser(&h.home);
        if no_browser {
            browser.0 = no_browser_here(&mut h);
        }
        let _server = RustServer(h.data.clone(), port);
        let checked = run(&h, &browser, &["notify", "check"], true);
        assert_eq!(checked.code, Some(0), "{id}: {}", checked.stdout);
        let log = h.data.join("notifier.log");
        let first = lines(&log);
        assert_eq!(first.len(), 1, "{id}: {first:?}");
        let command = first[0].split_once(" -execute ").unwrap().1.to_owned();
        let stored: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(h.data.join("day/notifications.json")).unwrap(),
        )
        .unwrap();
        let nid = stored["items"][0]["id"].as_str().unwrap().to_owned();

        // The pop-up runs in its own process, so wait for it, then a little
        // more: a second one would follow at once.
        let settled = |want: usize| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while lines(&log).len() < want && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
            lines(&log)
        };
        // A real click has /usr/bin on its PATH. The test PATH holds stubs
        // only, so `env` is named in full.
        let rest = command.strip_prefix("'env' ").expect("an env command");
        let command = format!("/usr/bin/env {rest}");
        let click = || {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", &command]);
            base(&mut cmd, &h);
            cmd.env("BROWSER", &browser.0).output().unwrap()
        };
        let clicked = click();
        assert_eq!(clicked.status.code(), Some(code), "{id}: {clicked:?}");
        // Damaged web state stops the click before the mark.
        let after: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(h.data.join("day/notifications.json")).unwrap(),
        )
        .unwrap();
        let status = if damaged { "new" } else { "read" };
        assert_eq!(after["items"][0]["status"], status, "{id}");
        let shown = settled(if code == 0 { 1 } else { 2 });
        if code == 0 {
            assert_eq!(shown.len(), 1, "{id}: {shown:?}");
        } else {
            assert_eq!(shown.len(), 2, "{id}: {shown:?}");
            let group = format!("-group careerbrew-open-error-{nid}");
            assert!(shown[1].contains("The web app did not open"), "{shown:?}");
            assert!(
                shown[1].contains(&format!("careerbrew notify open {nid}")),
                "{shown:?}"
            );
            assert!(shown[1].ends_with(&group), "{shown:?}");
            assert!(!shown[1].contains("-execute"), "{shown:?}");
            // A second click replaces the first explanation: the same group.
            assert_eq!(click().status.code(), Some(code), "{id}");
            let again = settled(3);
            assert_eq!(again.len(), 3, "{id}: {again:?}");
            assert_eq!(again[1], again[2], "{id}");

            // A reminder's click has no ID, and nothing was saved for it.
            let reminder = command
                .strip_suffix(&format!(" '{nid}'"))
                .expect("the ID is last");
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", reminder]);
            base(&mut cmd, &h);
            let reminded = cmd.env("BROWSER", &browser.0).output().unwrap();
            assert_eq!(reminded.status.code(), Some(code), "{id}: {reminded:?}");
            let shown = settled(4);
            assert_eq!(shown.len(), 4, "{id}: {shown:?}");
            assert!(
                shown[3].ends_with(
                    "-message To try again, run: careerbrew notify open -group careerbrew-open-error-list"
                ),
                "{shown:?}"
            );
        }

        // From a terminal: the same text and exit code, and no pop-up.
        let before = lines(&log).len();
        let typed = run(&h, &browser, &["notify", "open", &nid], true);
        assert_eq!(typed.code, Some(code), "{id}: {}", typed.stdout);
        assert_eq!(
            typed.stdout,
            String::from_utf8_lossy(&clicked.stdout),
            "{id}"
        );
        assert_eq!(settled(before).len(), before, "{id}");
        let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
        assert_eq!(
            events.matches("\"weblaunch\"").count(),
            if code == 0 { 0 } else { 3 },
            "{id}: {events}"
        );
    }
}

/// Waits until something listens on `127.0.0.1:port`.
fn until_listening(port: u16) {
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("nothing listens on {port}");
}

/// A home with a stored token, `lsof` on `PATH` and `serve_port: port`.
fn start_home(id: &'static str, port: u16) -> Home {
    let setting = Box::leak(format!("serve_port: {port}\n").into_boxed_str());
    let files = vec![("settings.yaml", &*setting), PLAIN, NATIVE_TOKEN];
    let mut h = rust_home(id, files);
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    h
}

/// `careerbrew open`: the exit code, stdout and stderr.
fn opened(h: &Home, browser: &(PathBuf, PathBuf)) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(BIN);
    cmd.arg("open");
    base(&mut cmd, h);
    let out = cmd.env("BROWSER", &browser.0).output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

fn executable(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(path, mode).unwrap();
}

/// The command lines a start takes for a careerbrew server, and the ones it
/// leaves alone. Each holder gives careerbrew's refusal, so only its command
/// line differs.
#[test]
fn open_recognizes_a_careerbrew_server_by_its_command_line() {
    let refusal = "401 Unauthorized|Connection: close||missing or wrong token";
    let cases: [(&'static str, &str, bool); 7] = [
        (
            "rows2088-cmd-front",
            "/repo/target/release/web-component serve --port 8765 --python /v/bin/python",
            true,
        ),
        (
            "rows2088-cmd-python",
            "/v/bin/python -m careerbrew serve --port 8765",
            true,
        ),
        (
            "rows2088-cmd-native",
            "/repo/target/release/careerbrew-native serve --port 8765",
            true,
        ),
        (
            "rows2088-cmd-open",
            "/repo/target/release/careerbrew-native open",
            false,
        ),
        (
            "rows2088-cmd-nativex",
            "/repo/target/release/careerbrew-nativex serve",
            false,
        ),
        (
            "rows2088-cmd-all",
            "/repo/target/release/web-component --all",
            false,
        ),
        ("rows2088-cmd-node", "node web-server serve", false),
    ];
    for (id, command, ours) in cases {
        use std::io::BufRead;
        let mut holder = Child(
            Command::new("/usr/bin/perl")
                .args(["-e", HOLDER, "0", refusal])
                .args(command.split(' '))
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut out = std::io::BufReader::new(holder.0.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let port = line
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("{id}: no listening port in {line:?}"));
        let h = start_home(id, port);
        let browser = fake_browser(&h.home);
        let _server = RustServer(h.data.clone(), port);
        let (code, said, _) = opened(&h, &browser);
        let stopped = holder.0.try_wait().unwrap().is_some();
        assert_eq!(stopped, ours, "{command}: {said}");
        assert_eq!(code, Some(if ours { 0 } else { 2 }), "{command}: {said}");
    }
}

/// A front that answers every request, under its own name. Its interpreter
/// takes an option, which then stands before the script in the command line.
const FRONT: &str = r#"#!/usr/bin/perl -w
use IO::Socket::INET;
my $s = IO::Socket::INET->new(
    LocalAddr => "127.0.0.1", LocalPort => $ARGV[2], Listen => 5, ReuseAddr => 1
) or die;
while (my $c = $s->accept) {
    sysread($c, my $request, 4096);
    print $c "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ok\": true}";
    close $c;
}
"#;

/// Stops the tracked pid only while it runs the test's front.
struct Front(PathBuf, String);

impl Drop for Front {
    fn drop(&mut self) {
        let pid = tracked_pid(&self.0);
        if command_line(&pid).contains(&self.1) {
            let _ = Command::new("/bin/kill").arg(&pid).output();
        }
    }
}

/// The named front replaces an older Python server and a server of no saved
/// kind, under any file name. With the front gone, the answering server stays.
#[test]
fn open_replaces_an_old_server_with_the_named_front() {
    for (id, name) in [
        ("rows2088-front", "web-component"),
        ("rows2088-my-front", "my-front"),
    ] {
        let port = free_port();
        let mut h = start_home(id, port);
        let front = h.home.join(name);
        executable(&front, FRONT);
        let browser = fake_browser(&h.home);
        let mut old = older_python_server(&h, port);
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/bin/sh");
        with_env(&mut h, "CAREERBREW_WEB_BIN", front.to_str().unwrap());
        let shown = front.canonicalize().unwrap().display().to_string();
        let _front = Front(h.data.clone(), shown.clone());
        let replaced = |h: &Home| {
            let (code, said, errors) = opened(h, &browser);
            assert_eq!(code, Some(0), "{name}: {said}{errors}");
            let pid = tracked_pid(&h.data);
            let command = command_line(&pid);
            assert!(command.contains(&shown), "{name}: {command}");
            (pid, errors)
        };
        let (first, errors) = replaced(&h);
        assert!(errors.contains("fix: unset CAREERBREW_WEB_BIN"), "{errors}");
        assert!(old.0.try_wait().unwrap().is_some(), "the old server runs");
        let web = h.data.join("day/web.json");
        let state = std::fs::read_to_string(&web).unwrap();
        assert!(state.contains("\"kind\": \"native\""), "{state}");
        // As the version before wrote it: no kind.
        std::fs::write(&web, format!("{{\"pid\": {first}, \"port\": {port}}}")).unwrap();
        let (second, _) = replaced(&h);
        assert_ne!(second, first, "{name}");
        // A renamed server needs its configured path, with or without a build.
        h.env.retain(|(key, _)| key != "CAREERBREW_WEB_BIN");
        if name == "my-front" {
            let (code, said, _) = opened(&h, &browser);
            assert_eq!(code, Some(2));
            assert!(
                said.contains("renamed") && said.contains("CAREERBREW_WEB_BIN"),
                "{said}"
            );
            assert_eq!(tracked_pid(&h.data), second);
        }
        let empty = h.home.join("unbuilt");
        std::fs::create_dir_all(&empty).unwrap();
        with_env(&mut h, "CAREERBREW_NATIVE_REPO", empty.to_str().unwrap());
        let (code, said, errors) = opened(&h, &browser);
        // Only a recognized serve command can be reused once the setting is gone.
        assert_eq!(
            code == Some(0),
            name == "web-component",
            "{name}: {said}{errors}"
        );
        if name == "my-front" {
            assert!(
                said.contains("renamed") && said.contains("CAREERBREW_WEB_BIN"),
                "{said}"
            );
        }
        assert_eq!(tracked_pid(&h.data), second, "{name}");
    }
}

/// A server started as Python starts it is replaced: from a link that
/// `CAREERBREW_WEB_BIN` names, and from `bin/my-front` when it names
/// `./bin/my-front`.
#[test]
fn open_replaces_an_old_server_started_from_a_link() {
    for (id, named, started) in [
        ("rows2088-linked", "linked-front", None),
        ("rows2088-written", "./bin/my-front", Some("bin/my-front")),
    ] {
        let port = free_port();
        let mut h = start_home(id, port);
        std::fs::create_dir_all(h.home.join("bin")).unwrap();
        let front = h.home.join("bin/my-front");
        executable(&front, FRONT);
        std::os::unix::fs::symlink(&front, h.home.join("linked-front")).unwrap();
        let browser = fake_browser(&h.home);
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/bin/sh");
        // The link is named in full; the other value as a user writes it.
        let link = h.home.join("linked-front").display().to_string();
        let (named, started) = match started {
            Some(started) => (named, started),
            None => (link.as_str(), link.as_str()),
        };
        with_env(&mut h, "CAREERBREW_WEB_BIN", named);
        let shown = front.canonicalize().unwrap().display().to_string();
        let _front = Front(h.data.clone(), shown.clone());
        let open = |h: &Home| {
            let mut cmd = Command::new(BIN);
            cmd.arg("open");
            base(&mut cmd, h);
            cmd.current_dir(&h.home).env("BROWSER", &browser.0);
            let out = cmd.output().unwrap();
            let text = String::from_utf8_lossy(&out.stderr).into_owned();
            assert_eq!(out.status.code(), Some(0), "{named}: {text}");
        };
        // The first start leaves the token the next one pings with.
        open(&h);
        stop_tracked(&h.data, port);
        let mut old = Child(
            Command::new(started)
                .current_dir(&h.home)
                .args(["serve", "--port", &port.to_string()])
                .spawn()
                .unwrap(),
        );
        until_listening(port);
        let state = format!("{{\"pid\": {}, \"port\": {port}}}", old.0.id());
        std::fs::write(h.data.join("day/web.json"), state).unwrap();
        open(&h);
        assert!(
            old.0.try_wait().unwrap().is_some(),
            "{named}: the old server runs"
        );
        let command = command_line(&tracked_pid(&h.data));
        assert!(command.contains(&shown), "{named}: {command}");
    }
    // Another program whose path holds a space and ends in the same words.
    let port = free_port();
    let mut h = start_home("rows2088-spaced", port);
    for dir in ["bin", "other bin"] {
        std::fs::create_dir_all(h.home.join(dir)).unwrap();
        executable(&h.home.join(dir).join("my-front"), FRONT);
    }
    let mut other = Child(
        Command::new(h.home.join("other bin/my-front"))
            .args(["serve", "--port", &port.to_string()])
            .spawn()
            .unwrap(),
    );
    until_listening(port);
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    let state = format!("{{\"pid\": {}, \"port\": {port}}}", other.0.id());
    std::fs::write(h.data.join("day/web.json"), state).unwrap();
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/bin/sh");
    with_env(&mut h, "CAREERBREW_WEB_BIN", "./bin/my-front");
    let browser = fake_browser(&h.home);
    let shown = h.home.join("bin/my-front").canonicalize().unwrap();
    let _front = Front(h.data.clone(), shown.display().to_string());
    let mut cmd = Command::new(BIN);
    cmd.arg("open");
    base(&mut cmd, &h);
    let out = cmd.current_dir(&h.home).env("BROWSER", &browser.0);
    let out = out.output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(other.0.try_wait().unwrap().is_none(), "stopped: {said}");
    assert_eq!(out.status.code(), Some(2), "{said}");
    assert!(said.contains("cannot be proven yours"), "{said}");
}

/// Each switch that cannot work says why and leaves the old server answering.
#[test]
fn open_keeps_the_old_server_when_a_switch_fails() {
    let port = free_port();
    let mut h = start_home("rows2088-failed-switch", port);
    let browser = fake_browser(&h.home);
    let mut old = older_python_server(&h, port);
    let front = h.home.join("web-component");
    let state = std::fs::read(h.data.join("day/web.json")).unwrap();
    let mut refused = |h: &Home, why: &str| {
        let (code, said, errors) = opened(h, &browser);
        assert_eq!(code, Some(2), "{why}: {said}{errors}");
        assert!(said.contains(why), "{why}: {said}");
        assert!(old.0.try_wait().unwrap().is_none(), "{why}: stopped");
        assert!(get(port, "/api/ping").0.contains("200"), "{why}");
        let now = std::fs::read(h.data.join("day/web.json")).unwrap();
        assert_eq!(now, state, "{why}");
    };
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/bin/sh");
    with_env(&mut h, "CAREERBREW_WEB_BIN", front.to_str().unwrap());
    refused(&h, "CAREERBREW_WEB_BIN");
    executable(&front, "#!/bin/sh\nexit 1\n");
    refused(&h, "does not start");
    h.env.retain(|(key, _)| key != "CAREERBREW_WEB_BIN");
    // A listener on IPv6 only, on the same port, blocks the switch too.
    let other = std::net::TcpListener::bind(("::1", port)).unwrap();
    refused(&h, "is taken");
    drop(other);
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let wanted = taken.local_addr().unwrap().port();
    std::fs::write(
        h.data.join("settings.yaml"),
        format!("serve_port: {wanted}\n"),
    )
    .unwrap();
    refused(&h, "is taken");
}

/// Listens on IPv6 only and answers nothing.
const V6_HOLDER: &str = r#"
use IO::Socket::IP;
my $s = IO::Socket::IP->new(LocalAddr => "::1", LocalPort => shift, Listen => 5) or die;
sleep 600;
"#;

/// A tracked pid that now listens on the port over IPv6 only is another
/// program: the ping proves nothing about it, so nothing stops or starts.
#[test]
fn open_stops_only_the_process_that_holds_the_answering_address() {
    for (id, kind) in [
        ("rows2088-v6-native", "\"kind\": \"native\", "),
        ("rows2088-v6-nokind", ""),
    ] {
        let port = free_port();
        let answer = "200 OK|Connection: close||{\"ok\": true}";
        let mut answering = Child(
            Command::new("/usr/bin/perl")
                .args(["-e", HOLDER, &port.to_string(), answer])
                .spawn()
                .unwrap(),
        );
        let mut stale = Child(
            Command::new("/usr/bin/perl")
                .args(["-e", V6_HOLDER, &port.to_string()])
                .spawn()
                .unwrap(),
        );
        until_listening(port);
        for _ in 0..100 {
            if std::net::TcpStream::connect(("::1", port)).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let h = start_home(id, port);
        let browser = fake_browser(&h.home);
        let web = h.data.join("day/web.json");
        std::fs::create_dir_all(h.data.join("day")).unwrap();
        let state = format!("{{{kind}\"pid\": {}, \"port\": {port}}}", stale.0.id());
        std::fs::write(&web, &state).unwrap();
        let (code, said, errors) = opened(&h, &browser);
        // Intentional difference from Python (#3064): no link without proof.
        assert_ne!(code, Some(0), "{id}: {said}{errors}");
        assert!(lines(&browser.1).is_empty(), "{id}");
        assert!(answering.0.try_wait().unwrap().is_none(), "{id}");
        assert!(stale.0.try_wait().unwrap().is_none(), "{id}");
        assert_eq!(std::fs::read_to_string(&web).unwrap(), state, "{id}");
    }
}

/// Answers pings until `USR1`, then closes its socket and stays.
const LEAVER: &str = r#"
use IO::Socket::INET;
my $s = IO::Socket::INET->new(
    LocalAddr => "127.0.0.1", LocalPort => shift, Listen => 5, ReuseAddr => 1
) or die;
my $gone = 0;
$SIG{USR1} = sub { $gone = 1 };
until ($gone) {
    my $ready = '';
    vec($ready, fileno($s), 1) = 1;
    next unless select($ready, undef, undef, 0.05) > 0;
    my $c = $s->accept or next;
    sysread($c, my $request, 4096);
    print $c "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ok\": true}";
    close $c;
}
close $s;
# The trial and the real start each signal once: a signal ends one sleep.
sleep 600 while 1;
"#;

/// The old server gives up the address while the new one is tried: it gets no
/// signal, and the new server starts.
#[test]
fn open_does_not_signal_a_server_that_left_during_the_trial() {
    let port = free_port();
    let mut old = Child(
        Command::new("/usr/bin/perl")
            .args(["-e", LEAVER, &port.to_string(), "careerbrew", "serve"])
            .spawn()
            .unwrap(),
    );
    until_listening(port);
    let mut h = start_home("rows2088-left", port);
    // The front makes the old server leave, then is the native server.
    let front = h.home.join("leaving-front");
    executable(
        &front,
        &format!(
            "#!/bin/sh\nkill -USR1 {}\nsleep 1\nunset CAREERBREW_WEB_BIN CAREERBREW_NATIVE\nexec '{BIN}' serve --port \"$3\"\n",
            old.0.id()
        ),
    );
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/bin/sh");
    with_env(&mut h, "CAREERBREW_WEB_BIN", front.to_str().unwrap());
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(
        h.data.join("day/web.json"),
        format!("{{\"pid\": {}, \"port\": {port}}}", old.0.id()),
    )
    .unwrap();
    let browser = fake_browser(&h.home);
    let _server = RustServer(h.data.clone(), port);
    let (code, said, errors) = opened(&h, &browser);
    assert_eq!(code, Some(0), "{said}{errors}");
    assert!(!errors.contains("stopped"), "{errors}");
    assert!(old.0.try_wait().unwrap().is_none(), "it was signalled");
    assert_ne!(tracked_pid(&h.data), old.0.id().to_string());
    assert!(get(port, "/api/ping").0.contains("200"));
}

/// What the program saves as the build of a server it started.
fn this_build() -> String {
    let meta = std::fs::metadata(BIN).unwrap();
    let changed = meta.modified().unwrap();
    let nanos = changed.duration_since(std::time::UNIX_EPOCH).unwrap();
    format!("{}-{}", meta.len(), nanos.as_nanos())
}

/// A home with a stored token where `lsof` names the holder of `port`.
fn upgrade_home(id: &'static str, port: u16) -> Home {
    let setting = Box::leak(format!("serve_port: {port}\n").into_boxed_str());
    let files = vec![("settings.yaml", &*setting), PLAIN, NATIVE_TOKEN];
    let mut h = rust_home(id, files);
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    h
}

/// Waits for a server on `port` and saves it in `day/web.json`, with the
/// fields `more`.
fn save_server(h: &Home, pid: u32, port: u16, more: &str) -> String {
    until_listening(port);
    let state = format!("{{{more}\"kind\": \"native\", \"pid\": {pid}, \"port\": {port}}}");
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(h.data.join("day/web.json"), &state).unwrap();
    state
}

/// A Rust server on `port`, started outside the command under test.
fn running_server(h: &Home, port: u16) -> Child {
    let mut cmd = Command::new(BIN);
    cmd.args(["serve", "--port", &port.to_string()]);
    base(&mut cmd, h);
    Child(cmd.stdout(std::process::Stdio::null()).spawn().unwrap())
}

/// A server saved with another build, or with none, is replaced once: the
/// next `open` keeps the new one (#2011).
#[test]
fn open_replaces_a_rust_server_an_older_build_started() {
    for (id, more) in [
        ("rust28a-old-build", "\"build\": \"1-1\", "),
        ("rust28a-no-build", ""),
    ] {
        let port = free_port();
        let h = upgrade_home(id, port);
        let browser = fake_browser(&h.home);
        let mut old = running_server(&h, port);
        save_server(&h, old.0.id(), port, more);
        let _rust = RustServer(h.data.clone(), port);
        let mut cmd = Command::new(BIN);
        cmd.arg("open");
        base(&mut cmd, &h);
        let out = cmd.env("BROWSER", &browser.0).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{id}");
        let said = String::from_utf8(out.stderr).unwrap();
        let stopped = format!(
            "stopped the web server an older careerbrew started (pid {}, port {port})",
            old.0.id()
        );
        assert!(said.contains(&stopped), "{id}: {said}");
        assert!(old.0.try_wait().unwrap().is_some(), "{id}: the old runs");
        let new = tracked_pid(&h.data);
        let state = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
        let build = format!("\"build\": \"{}\"", this_build());
        assert!(state.contains(&build), "{id}: {state}");
        assert_eq!(run(&h, &browser, &["open"], true).code, Some(0), "{id}");
        assert_eq!(tracked_pid(&h.data), new, "{id}");
    }
}

/// The new server does not start: the older one keeps running and stays
/// saved.
#[test]
fn open_keeps_an_older_server_when_the_new_one_does_not_start() {
    let port = free_port();
    let mut h = upgrade_home("rust28a-new-fails", port);
    let browser = fake_browser(&h.home);
    let mut old = running_server(&h, port);
    let state = save_server(&h, old.0.id(), port, "");
    server::named_front_here(&mut h);
    with_env(&mut h, "CAREERBREW_WEB_BIN", "/usr/bin/false");
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/usr/bin/false");
    let out = run(&h, &browser, &["open"], true);
    assert_ne!(out.code, Some(0), "{}", out.stdout);
    assert!(
        out.stdout.contains("the new web server does not start"),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("; cause: it ended (exit status: 1)"),
        "{}",
        out.stdout
    );
    assert!(out.links.is_empty());
    assert!(old.0.try_wait().unwrap().is_none(), "the old server ended");
    let saved = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
    assert_eq!(saved, state);
}

/// A new server that is still starting when the wait ends, or that lost its
/// port, is named as such, with the last new line in the log. Two private terms
/// that overlap leave no part of either (#3318).
#[test]
fn open_names_why_the_new_server_did_not_start() {
    let slow = "echo 'synthetic cinderholtquarry still loading' >&2\nexec sleep 60";
    let taken = "exec /usr/bin/perl -MIO::Socket::INET -e '\
        my $held = IO::Socket::INET->new(LocalAddr => \"127.0.0.1\", \
        LocalPort => $ARGV[0], Listen => 1) or die; exit 1 if fork; sleep 60' \"$3\"";
    for (id, script, cause) in [
        (
            "rust28a-new-slow",
            slow,
            "; cause: it did not answer in 20 s: synthetic [REDACTED] still loading",
        ),
        (
            "rust28a-new-taken",
            taken,
            "; cause: another program took port ",
        ),
    ] {
        let port = free_port();
        let mut h = upgrade_home(id, port);
        std::fs::write(
            h.data.join("sensitive-terms.txt"),
            "cinderholt\nholtquarry\n",
        )
        .unwrap();
        let browser = fake_browser(&h.home);
        let mut old = running_server(&h, port);
        save_server(&h, old.0.id(), port, "");
        server::named_front_here(&mut h);
        let front = h.home.join("front");
        executable(&front, &format!("#!/bin/sh\n{script}\n"));
        with_env(&mut h, "CAREERBREW_WEB_BIN", front.to_str().unwrap());
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/usr/bin/false");
        let out = run(&h, &browser, &["open"], true);
        assert_ne!(out.code, Some(0), "{id}: {}", out.stdout);
        assert!(out.stdout.contains(cause), "{id}: {}", out.stdout);
        assert!(!out.stdout.contains("cinderholt"), "{id}: {}", out.stdout);
        assert!(!out.stdout.contains("quarry"), "{id}: {}", out.stdout);
        assert!(old.0.try_wait().unwrap().is_none(), "{id}: the old ended");
    }
}

/// The last lines of `logs/web.log`, for a failed check: a CI job keeps no
/// other copy of them.
fn web_log_end(h: &Home) -> String {
    let all = lines(&h.data.join("logs/web.log"));
    let last = &all[all.len().saturating_sub(20)..];
    format!("\nweb.log ends:\n{}", last.join("\n"))
}

/// Count by selector after the second owner check enters stop_answering.
/// A failed probe does not advance the counter. A retry must repeat it.
fn interrupted_lookup(stage: &str, fault: &str, refuses: bool) -> usize {
    let port = free_port();
    let mut h = upgrade_home("rust28a-interrupted", port);
    let browser = fake_browser(&h.home);
    let mut old = if matches!(stage, "term" | "kill" | "after-kill") {
        ignores_term(&h, port)
    } else {
        running_server(&h, port)
    };
    let saved = save_server(&h, old.0.id(), port, "");
    let _rust = RustServer(h.data.clone(), port);
    executable(
        &h.home.join("lsof"),
        &format!(
            r#"#!/bin/sh
PATH=/usr/bin:/bin:/usr/sbin
case " $* " in
  *' -u '*) kind=owner ;;
  *' -i4TCP@'*) kind=address ;;
  *) kind=all ;;
esac
if test "$kind" = address; then
  if test ! -f "$HOME/owner"; then exec lsof "$@"; fi
  if test "$(cat "$HOME/owner")" = 1; then kind=trial; fi
fi
# Exclude clear_port probes after open announces the stop.
if test "$kind" = all && test -f "$HOME/address" && ! grep -q 'stopped the web server' "$HOME/diagnostic"; then
  case "$(cat "$HOME/address")" in
    2) kind=poll ;;
    3) kind=final ;;
  esac
fi
n=0
if test -f "$HOME/$kind"; then read -r n < "$HOME/$kind"; fi
n=$((n+1))
point="$kind-$n"
case "$point" in
  owner-2) point=owner ;;
  trial-1) point=trial ;;
  address-1) point=proof ;;
  address-2) point=signal ;;
  address-3) point=kill ;;
  poll-1) point=term; if test "{stage}" = after-term; then point=after-term; fi ;;
  final-1) point=after-kill ;;
esac
echo "$point" >> "$HOME/probes"
if test "$point" = "{stage}" && {{ {refuses} || test ! -e "$HOME/interrupted"; }}; then
  touch "$HOME/interrupted"
  {fault}
fi
echo "$n" > "$HOME/$kind"
exec lsof "$@"
"#
        ),
    );
    let path = format!("{}:/usr/bin:/bin:/usr/sbin", h.home.display());
    with_env(&mut h, "PATH", &path);
    let diagnostic = h.home.join("diagnostic");
    let mut cmd = Command::new(BIN);
    base(&mut cmd, &h);
    let result = cmd
        .arg("open")
        .env("BROWSER", &browser.0)
        .stderr(std::fs::File::create(&diagnostic).unwrap())
        .output()
        .unwrap();
    let stderr = std::fs::read_to_string(diagnostic).unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(
        h.home.join("interrupted").exists(),
        "{stage} was not reached: {:?}, {stdout}{stderr}{}",
        lines(&h.home.join("probes")),
        web_log_end(&h)
    );
    if refuses {
        assert_ne!(result.status.code(), Some(0), "{stage}");
        assert!(old.0.try_wait().unwrap().is_none(), "{stage}");
        assert_eq!(
            std::fs::read_to_string(h.data.join("day/web.json")).unwrap(),
            saved
        );
        assert!(!stderr.contains("stopped the web server"));
    } else {
        assert_eq!(
            result.status.code(),
            Some(0),
            "{stage}: {:?}, {stdout}{stderr}{}",
            lines(&h.home.join("probes")),
            web_log_end(&h)
        );
        assert!(old.0.try_wait().unwrap().is_some(), "{stage}");
        assert_ne!(tracked_pid(&h.data), old.0.id().to_string());
        assert!(
            stderr.contains("stopped the web server"),
            "{stage} on port {port}: {stderr}{stdout}{:?}\nevents:\n{}{}",
            lines(&h.home.join("probes")),
            lines(&h.data.join("logs/events.jsonl")).join("\n"),
            web_log_end(&h)
        );
        assert!(
            !lines(&h.data.join("logs/events.jsonl"))
                .iter()
                .any(|line| line.contains("web.untracked")),
            "{stage}: stopped through untracked cleanup"
        );
    }
    lines(&h.home.join("probes"))
        .iter()
        .filter(|point| *point == stage)
        .count()
}

#[test]
fn listener_lookup_has_its_own_time_and_system_paths() {
    use careerbrew_cli::steps::rust28a::{listener_tool, ping_deadline};
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    let clock = Cell::new(Instant::now());
    let end = ping_deadline(
        2,
        || {
            clock.set(clock.get() + Duration::from_secs(8));
            true
        },
        || clock.get(),
    )
    .unwrap();
    assert_eq!(end.duration_since(clock.get()), Duration::from_secs(2));
    assert!(ping_deadline(2, || false, || panic!("no ping without proof")).is_none());
    for installed in ["/usr/bin/lsof", "/usr/sbin/lsof"] {
        assert_eq!(listener_tool(|path| path == installed), Ok(installed));
    }
    assert!(listener_tool(|_| false).unwrap_err().contains("lsof"));
}

#[test]
fn open_limits_the_retry_to_the_remaining_lookup_budget() {
    use careerbrew_cli::steps::rust28a::{PROCESS_LOOKUP, STOP_POLL};
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    let seconds = Duration::from_secs;
    for (budget, elapsed, success, expected) in [
        (PROCESS_LOOKUP, 3, true, vec![10]),
        (PROCESS_LOOKUP, 1, false, vec![10, 10]),
        (PROCESS_LOOKUP, 10, false, vec![10, 5]),
        (PROCESS_LOOKUP, 15, false, vec![10]),
        (STOP_POLL, 2, false, vec![2, 2]),
    ] {
        let clock = Cell::new(Instant::now());
        let mut attempts = Vec::new();
        let answer = budget.lookup(
            || clock.get(),
            |limit| {
                attempts.push(limit);
                clock.set(clock.get() + seconds(elapsed));
                success.then_some(())
            },
        );
        assert_eq!(answer.is_some(), success);
        assert_eq!(
            attempts,
            expected.into_iter().map(seconds).collect::<Vec<_>>()
        );
    }
}

#[test]
fn open_retries_a_failed_lookup_while_replacing_its_server() {
    for stage in [
        "proof",
        "signal",
        "owner",
        "trial",
        "term",
        "after-term",
        "kill",
        "after-kill",
    ] {
        assert_eq!(
            interrupted_lookup(stage, "echo busy >&2; exit 1", false),
            2,
            "{stage}"
        );
    }
}

#[test]
fn open_retries_a_timed_out_lookup_while_replacing_its_server() {
    // Each lookup owns its home, port and server. Limit concurrent servers
    // to four and pair each initial probe with a later stop probe.
    std::thread::scope(|scope| {
        for pair in [
            ["signal", "term"],
            ["proof", "after-term"],
            ["owner", "kill"],
            ["trial", "after-kill"],
        ] {
            scope.spawn(move || {
                for stage in pair {
                    assert_eq!(
                        interrupted_lookup(stage, "exec sleep 60", false),
                        2,
                        "{stage}"
                    );
                }
            });
        }
    });
}

#[test]
fn open_needs_proof_before_signalling_and_before_claiming_a_stop() {
    assert_eq!(interrupted_lookup("signal", "exit 0", true), 1);
    assert_eq!(interrupted_lookup("owner", "lsof \"$@\"; exit 1", true), 2);
    assert_eq!(interrupted_lookup("proof", "kill -TERM $$", false), 2);
    assert_eq!(
        interrupted_lookup("proof", "echo busy >&2; exit 0", false),
        2
    );
    for stage in ["signal", "term"] {
        assert_eq!(interrupted_lookup(stage, "exit 1", true), 1, "{stage}");
    }
}

fn ignores_term(h: &Home, port: u16) -> Child {
    let mut cmd = Command::new("/bin/sh");
    let script = "trap '' TERM; exec \"$0\" serve --port \"$1\"";
    cmd.args(["-c", script, BIN, &port.to_string()]);
    base(&mut cmd, h);
    Child(cmd.stdout(std::process::Stdio::null()).spawn().unwrap())
}

/// An older server that ignores SIGTERM is killed, then replaced.
#[test]
fn open_kills_an_older_server_that_ignores_sigterm() {
    let port = free_port();
    let h = upgrade_home("rust28a-ignores-term", port);
    let browser = fake_browser(&h.home);
    let mut old = ignores_term(&h, port);
    save_server(&h, old.0.id(), port, "");
    let term = Command::new("/bin/kill")
        .args(["-TERM", &old.0.id().to_string()])
        .status()
        .unwrap();
    assert!(term.success());
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(old.0.try_wait().unwrap().is_none(), "SIGTERM ended it");
    let _rust = RustServer(h.data.clone(), port);
    let out = run(&h, &browser, &["open"], true);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    assert!(old.0.try_wait().unwrap().is_some(), "the old server runs");
    assert_ne!(tracked_pid(&h.data), old.0.id().to_string());
    assert_eq!(out.links.len(), 1);
}

/// A plugin installed while the server runs reaches the next request.
#[test]
fn a_running_server_reads_a_plugin_installed_after_its_start() {
    let h = rust_home(
        "rust28a-late-plugin",
        vec![
            ("settings.yaml", "timezone: Etc/UTC\n"),
            PLAIN,
            NATIVE_TOKEN,
        ],
    );
    let (_child, port) = serve_rust(&h);
    let (status, before) = get(port, "/api/config");
    assert!(status.contains("200"), "{status} {before}");
    assert!(!before.contains("15:07"), "{before}");
    let plugin = h.data.join("plugins/example-plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults:\n  work_end: '15:07'\n",
    )
    .unwrap();
    std::fs::write(plugin.join("teams.yaml"), "team-a: {}\n").unwrap();
    std::fs::write(
        h.data.join("plugins.lock.json"),
        r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
    )
    .unwrap();
    let (status, after) = get(port, "/api/config");
    assert!(status.contains("200"), "{status} {after}");
    assert!(after.contains("15:07"), "{after}");
}

/// A saved pid that another program holds now is never signalled, although it
/// holds the port and answers: `open` leaves it and says so.
#[test]
fn open_never_signals_a_saved_pid_that_is_another_program() {
    let port = free_port();
    let h = upgrade_home("rust28a-stale-pid", port);
    let browser = fake_browser(&h.home);
    let mut cmd = Command::new(server::launcher(&h));
    cmd.args(["serve", "--port", &port.to_string()]);
    base(&mut cmd, &h);
    let mut other = Child(cmd.stdout(std::process::Stdio::null()).spawn().unwrap());
    let state = save_server(&h, other.0.id(), port, "");
    let out = run(&h, &browser, &["open"], true);
    assert_ne!(out.code, Some(0), "{}", out.stdout);
    assert!(out.stdout.contains("so it keeps running"), "{}", out.stdout);
    assert!(out.links.is_empty());
    assert!(other.0.try_wait().unwrap().is_none(), "it was signalled");
    let saved = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
    assert_eq!(saved, state);

    // A different free port remains usable without touching the old holder.
    let fresh = free_port();
    std::fs::write(
        h.data.join("settings.yaml"),
        format!("serve_port: {fresh}\n"),
    )
    .unwrap();
    let _server = RustServer(h.data.clone(), fresh);
    let moved = run(&h, &browser, &["open"], true);
    assert_eq!(moved.code, Some(0), "{}", moved.stdout);
    assert_eq!(moved.links.len(), 1);
    assert!(moved.links[0].starts_with(&format!("http://127.0.0.1:{fresh}/")));
    assert!(other.0.try_wait().unwrap().is_none());
}

/// Two builds started one after the other end with the newer one, and the
/// older one does not take the port back.
#[test]
fn an_older_build_keeps_the_server_of_a_newer_one() {
    let port = free_port();
    let h = upgrade_home("rust28a-two-builds", port);
    let browser = fake_browser(&h.home);
    let older = h._dir.path().join("older-build");
    std::fs::create_dir_all(&older).unwrap();
    let older = older.join("careerbrew-native");
    // Another process writes the copy, so no thread here holds it open.
    let copied = Command::new("/bin/cp")
        .arg(BIN)
        .arg(&older)
        .status()
        .unwrap();
    assert!(copied.success());
    let built = std::fs::metadata(BIN).unwrap().modified().unwrap();
    std::fs::File::open(&older)
        .unwrap()
        .set_modified(built - std::time::Duration::from_secs(3600))
        .unwrap();
    let open = |program: &Path| {
        let mut cmd = Command::new(program);
        cmd.arg("open");
        base(&mut cmd, &h);
        let out = cmd.env("BROWSER", &browser.0).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert_eq!(out.status.code(), Some(0), "{program:?}: {said}");
        tracked_pid(&h.data)
    };
    let _rust = RustServer(h.data.clone(), port);
    let first = open(&older);
    let newer = open(Path::new(BIN));
    assert_ne!(newer, first);
    assert_eq!(open(&older), newer);
    assert_eq!(open(Path::new(BIN)), newer);
}

/// A log that cannot be opened is found before the older server stops.
#[test]
fn open_keeps_an_older_server_when_the_log_cannot_be_opened() {
    let port = free_port();
    let h = upgrade_home("rust28a-no-log", port);
    let browser = fake_browser(&h.home);
    let mut old = running_server(&h, port);
    let state = save_server(&h, old.0.id(), port, "");
    std::fs::create_dir_all(h.data.join("logs/web.log")).unwrap();
    let out = run(&h, &browser, &["open"], true);
    assert_ne!(out.code, Some(0), "{}", out.stdout);
    assert!(
        out.stdout.contains("the old web server keeps running"),
        "{}",
        out.stdout
    );
    assert!(old.0.try_wait().unwrap().is_none(), "the old server ended");
    let saved = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
    assert_eq!(saved, state);
}

/// The trial passes and the real start fails: one line says so and names the
/// command that starts the server.
#[test]
fn open_says_how_to_start_when_the_new_server_fails_after_the_old_stopped() {
    let port = free_port();
    let mut h = upgrade_home("rust28a-second-fails", port);
    let browser = fake_browser(&h.home);
    let mut old = running_server(&h, port);
    save_server(&h, old.0.id(), port, "");
    server::named_front_here(&mut h);
    let front = h._dir.path().join("front-once");
    let started = h._dir.path().join("front-started");
    std::fs::write(
        &front,
        format!(
            "#!/bin/sh\n[ -e '{}' ] && exit 3\n: > '{}'\nunset CAREERBREW_WEB_BIN CAREERBREW_NATIVE\nexec '{BIN}' serve --port \"$3\"\n",
            started.display(),
            started.display()
        ),
    )
    .unwrap();
    let done = Command::new("/bin/chmod").arg("+x").arg(&front).status();
    assert!(done.unwrap().success());
    with_env(&mut h, "CAREERBREW_WEB_BIN", front.to_str().unwrap());
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/usr/bin/false");
    let out = run(&h, &browser, &["open"], true);
    assert_ne!(out.code, Some(0), "{}", out.stdout);
    let line = "the old web server stopped and the new one did not start";
    assert!(out.stdout.contains(line), "{}", out.stdout);
    assert!(out.stdout.contains("careerbrew open"), "{}", out.stdout);
    assert!(old.0.try_wait().unwrap().is_some(), "the old server runs");
    assert!(out.links.is_empty());
}

/// `open` from a copy of the program while an older server runs. Its first
/// process lookup runs `change`, with the copy as `$PROGRAM`.
fn open_while_the_program_changes(
    id: &'static str,
    change: &str,
) -> (Home, Run, Child, PathBuf, RustServer) {
    let port = free_port();
    let mut h = upgrade_home(id, port);
    let browser = fake_browser(&h.home);
    let folder = h._dir.path().join("program");
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join("careerbrew-native");
    // Another process writes the copy, so no thread here holds it open.
    let copied = Command::new("/bin/cp").arg(BIN).arg(&program).status();
    assert!(copied.unwrap().success());
    let old = running_server(&h, port);
    save_server(&h, old.0.id(), port, "");
    executable(
        &h.home.join("lsof"),
        &format!(
            r#"#!/bin/sh
PATH=/usr/bin:/bin:/usr/sbin
PROGRAM='{}'
if mkdir "$HOME/changed" 2>/dev/null; then
  {change}
fi
exec lsof "$@"
"#,
            program.display()
        ),
    );
    let path = format!("{}:/usr/bin:/bin:/usr/sbin", h.home.display());
    with_env(&mut h, "PATH", &path);
    let mut cmd = Command::new(&program);
    cmd.arg("open");
    base(&mut cmd, &h);
    let done = cmd.env("BROWSER", &browser.0).output().unwrap();
    assert!(h.home.join("changed").is_dir(), "no lookup ran");
    let out = Run {
        code: done.status.code(),
        stdout: String::from_utf8_lossy(&done.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&done.stderr).into_owned(),
        links: lines(&browser.1),
        events: Vec::new(),
    };
    let guard = RustServer(h.data.clone(), port);
    (h, out, old, program, guard)
}

/// An update or a build puts a new file at the path while `open` runs: the new
/// server starts from it (#2850). Linux names the old one "… (deleted)".
#[test]
fn open_starts_the_server_after_the_program_is_replaced() {
    let (h, out, mut old, _program, _rust) = open_while_the_program_changes(
        "rust28a-replaced",
        r#"cp "$PROGRAM" "$PROGRAM.new" && mv "$PROGRAM.new" "$PROGRAM""#,
    );
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert!(old.0.try_wait().unwrap().is_some(), "the old server runs");
    assert_ne!(tracked_pid(&h.data), old.0.id().to_string());
    assert_eq!(out.links.len(), 1, "{}", out.stdout);
}

/// With no file at the path, `open` names it and the repair, and the old
/// server keeps running.
#[test]
fn open_names_the_path_when_the_program_is_gone() {
    let (_h, out, mut old, program, _rust) =
        open_while_the_program_changes("rust28a-gone", r#"rm "$PROGRAM""#);
    assert_ne!(out.code, Some(0), "{}", out.stdout);
    let said = format!("the careerbrew program is not at {}", program.display());
    assert!(out.stdout.contains(&said), "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout
            .contains("run the command again; if that fails, install careerbrew again"),
        "{}",
        out.stdout
    );
    assert!(old.0.try_wait().unwrap().is_none(), "the old server ended");
    assert!(out.links.is_empty());
}
