//! The web token and its sign-in cookie, asked of a running `careerbrew serve`
//! (#141, #2088). No Python runs. Synthetic data only.

mod common;

use common::{base, prepare_setup, with_env, Home, Setup, BIN};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const TOKEN: &str = "synthetic-web-token-0123456789";
const CREATED: &str = "2026-10-01T09:00:00+00:00";
const NOW: &str = "2026-10-02T09:00:00+00:00";

struct Server(Child, u16, String);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A plaintext home with a stored token and a built web app.
fn home(extra: &str) -> Home {
    let settings = Box::leak(format!("timezone: Etc/UTC\n{extra}").into_boxed_str());
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(vec![(".plaintext", ""), ("settings.yaml", &*settings)].into_boxed_slice());
    let mut home = prepare_setup(&Setup {
        id: "web-sign-in",
        cli: &[],
        files,
    });
    let checkout = home.home.join("checkout");
    std::fs::create_dir_all(checkout.join("web/dist")).unwrap();
    std::fs::write(checkout.join("web/dist/index.html"), "<!doctype html>").unwrap();
    with_env(
        &mut home,
        "CAREERBREW_NATIVE_REPO",
        checkout.to_str().unwrap(),
    );
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    store(&home, TOKEN, CREATED);
    home
}

fn token_file(home: &Home) -> PathBuf {
    home.data.join("day/web-token.json")
}

fn store(home: &Home, token: &str, created: &str) {
    std::fs::create_dir_all(home.data.join("day")).unwrap();
    let record = json!({"token": token, "created": created});
    std::fs::write(token_file(home), record.to_string()).unwrap();
}

fn stored(home: &Home) -> String {
    let text = std::fs::read_to_string(token_file(home)).unwrap();
    let record: Value = serde_json::from_str(&text).unwrap();
    record["token"].as_str().unwrap().to_owned()
}

fn command(home: &Home, now: &str, args: &[&str]) -> Command {
    let mut command = Command::new(BIN);
    command.args(args);
    base(&mut command, home);
    command.env("CAREERBREW_NOW", now);
    command
}

/// `careerbrew serve --port 0` with `envs`; keeps the first line it prints.
fn serve_with(home: &Home, now: &str, envs: &[(&str, &str)]) -> Server {
    let mut command = command(home, now, &["serve", "--port", "0"]);
    command
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut server = Server(command.spawn().unwrap(), 0, String::new());
    let stdout = server.0.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(BufReader::new(stdout).lines().next());
    });
    let line = receive
        .recv_timeout(Duration::from_secs(30))
        .expect("the server did not start in time")
        .expect("the server ended")
        .unwrap();
    server.1 = line
        .split_once("http://127.0.0.1:")
        .and_then(|(_, rest)| rest.split('/').next())
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line}"));
    server.2 = line;
    server
}

fn serve(home: &Home, now: &str) -> Server {
    serve_with(home, now, &[])
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }
}

/// One request. `headers` are `Name: value` lines; a `Host` line replaces the
/// server's own.
fn ask(server: &Server, method: &str, path: &str, headers: &[String], body: &str) -> Reply {
    let port = server.1;
    let mut lines: String = headers.iter().map(|line| format!("{line}\r\n")).collect();
    if !headers.iter().any(|line| line.starts_with("Host:")) {
        lines = format!("Host: 127.0.0.1:{port}\r\n{lines}");
    }
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\n{lines}Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let mut head = head.lines();
    let status = head.next().unwrap().split_whitespace().nth(1).unwrap();
    Reply {
        status: status.parse().unwrap(),
        headers: head
            .filter_map(|line| line.split_once(": "))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        body: body.to_owned(),
    }
}

fn token(value: &str) -> String {
    format!("X-Careerbrew-Token: {value}")
}

fn site(value: &str) -> String {
    format!("Sec-Fetch-Site: {value}")
}

fn cookie(server: &Server, value: &str) -> String {
    format!("Cookie: careerbrew-{}={value}", server.1)
}

/// `GET /api/overview` with `value` as the token header.
fn overview(server: &Server, value: &str) -> Reply {
    ask(server, "GET", "/api/overview", &[token(value)], "")
}

/// A browser that appends each link it gets to a file.
fn fake_browser(home: &Home) -> (String, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let log = home.home.join("browser.log");
    let bin = home.home.join("fake-browser");
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n", log.display());
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin.to_str().unwrap().to_owned(), log)
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn events(home: &Home) -> Vec<Value> {
    lines(&home.data.join("logs/events.jsonl"))
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// A tab opened before a restart keeps working, and a start never takes the
/// token from the environment into the server it launches.
#[test]
fn a_started_server_keeps_the_stored_token_across_a_restart() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let home = home(&format!("serve_port: {port}\n"));
    let (browser, links) = fake_browser(&home);
    let open = || {
        let out = command(&home, NOW, &["open"])
            .env("BROWSER", &browser)
            .env(
                "CAREERBREW_SERVE_TOKEN",
                "synthetic-pinned-token-0123456789",
            )
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let said = String::from_utf8(out.stdout).unwrap();
        assert!(
            !said.contains(TOKEN),
            "an agent's stdout got the token: {said}"
        );
    };
    let pid = || {
        let state: Value =
            serde_json::from_str(&std::fs::read_to_string(home.data.join("day/web.json")).unwrap())
                .unwrap();
        assert!(
            state.get("token").is_none(),
            "web.json holds a token: {state}"
        );
        state["pid"].as_i64().unwrap().to_string()
    };
    // Stops whatever server is tracked, also when a check below fails.
    struct Stop(PathBuf);
    impl Drop for Stop {
        fn drop(&mut self) {
            let text = std::fs::read_to_string(&self.0).unwrap_or_default();
            if let Some(pid) = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|state| state["pid"].as_i64())
            {
                let _ = Command::new("/bin/kill").arg(pid.to_string()).output();
            }
        }
    }
    let _stop = Stop(home.data.join("day/web.json"));
    let server = |port| {
        Server(
            Command::new("/bin/true").spawn().unwrap(),
            port,
            String::new(),
        )
    };

    open();
    let first = pid();
    let tab = server(port);
    assert_eq!(overview(&tab, TOKEN).status, 200);
    assert_eq!(
        overview(&tab, "synthetic-pinned-token-0123456789").status,
        401,
        "the background server took the token from the environment"
    );
    assert!(Command::new("/bin/kill")
        .args(["-KILL", &first])
        .status()
        .unwrap()
        .success());
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        std::thread::sleep(Duration::from_millis(50));
    }
    open();
    assert_ne!(pid(), first, "a new server");
    assert_eq!(overview(&tab, TOKEN).status, 200, "the old tab's token");
    assert_eq!(stored(&home), TOKEN);
    let opened = lines(&links);
    assert_eq!(opened.len(), 2);
    assert!(opened
        .iter()
        .all(|link| link.ends_with(&format!("token={TOKEN}"))));
    for name in ["events.jsonl", "web.log"] {
        let log = std::fs::read_to_string(home.data.join("logs").join(name)).unwrap_or_default();
        assert!(!log.contains(TOKEN), "{name} holds the token");
    }
}

#[test]
fn a_tab_with_the_token_gets_an_httponly_strict_cookie_for_127_0_0_1() {
    let home = home("");
    let server = serve(&home, NOW);
    let set = |headers: &[String]| ask(&server, "POST", "/api/session", headers, "");

    let reply = set(&[token(TOKEN)]);
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert!(!reply.body.contains(TOKEN));
    // 30 days from `CREATED`, one day of them gone.
    assert_eq!(
        reply.header("Set-Cookie"),
        Some(
            format!(
                "careerbrew-{}={TOKEN}; Max-Age=2505600; Path=/; HttpOnly; SameSite=Strict",
                server.1
            )
            .as_str()
        )
    );

    let wrong = set(&[token("synthetic-wrong-token-0123456789")]);
    assert_eq!((wrong.status, wrong.header("Set-Cookie")), (401, None));
    let named = set(&[token(TOKEN), format!("Host: localhost:{}", server.1)]);
    assert_eq!((named.status, named.header("Set-Cookie")), (200, None));
    let cross = set(&[token(TOKEN), site("cross-site")]);
    assert_eq!((cross.status, cross.header("Set-Cookie")), (403, None));
}

#[test]
fn the_cookie_restores_the_token_for_this_apps_own_pages_only() {
    let home = home("");
    let server = serve(&home, NOW);
    let restore = |headers: &[String]| ask(&server, "GET", "/api/session", headers, "");
    let jar = cookie(&server, TOKEN);

    let reply = restore(&[jar.clone(), site("same-origin")]);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json(), json!({"token": TOKEN}));
    assert_eq!(
        reply.header("Cross-Origin-Resource-Policy"),
        Some("same-origin")
    );
    assert_eq!(reply.header("Cache-Control"), Some("no-store"));
    // An older browser sends no Sec-Fetch-Site.
    assert_eq!(restore(std::slice::from_ref(&jar)).status, 200);
    for other in ["cross-site", "same-site", "none"] {
        assert_eq!(restore(&[jar.clone(), site(other)]).status, 403, "{other}");
    }
    assert_eq!(restore(&[site("cross-site")]).status, 403);
    assert_eq!(restore(&[site("same-origin")]).status, 401);
    let wrong = cookie(&server, "synthetic-wrong-token-0123456789");
    assert_eq!(restore(&[wrong, site("same-origin")]).status, 401);
    let other_port = format!("Cookie: careerbrew-1={TOKEN}");
    assert_eq!(restore(&[other_port, site("same-origin")]).status, 401);
    let rebound = "Host: evil.example.com".to_owned();
    assert_eq!(
        restore(&[jar.clone(), site("same-origin"), rebound]).status,
        403
    );
    let among = format!("Cookie: theme=dark; careerbrew-{}={TOKEN}; x=1", server.1);
    assert_eq!(restore(&[among, site("same-origin")]).status, 200);
}

#[test]
fn every_other_api_route_still_needs_the_token_header() {
    let home = home("");
    let server = serve(&home, NOW);
    let signed = [cookie(&server, TOKEN), site("same-origin")];
    for path in [
        "/api/overview",
        "/api/today",
        "/api/changes",
        "/api/ping",
        "/api/config",
    ] {
        let reply = ask(&server, "GET", path, &signed, "");
        assert_eq!(reply.status, 401, "{path}");
        let error = reply.json()["error"].as_str().unwrap().to_owned();
        assert!(error.contains("careerbrew open"), "{path}: {error}");
    }
    let add = ask(&server, "POST", "/api/tasks", &signed, r#"{"title":"x"}"#);
    assert_eq!(add.status, 401);
    assert!(!home.data.join("work/tasks.yaml").exists());
    assert_eq!(overview(&server, TOKEN).status, 200);
}

#[test]
fn rotate_token_signs_out_the_old_token_at_once() {
    let home = home("");
    let server = serve(&home, NOW);
    assert_eq!(overview(&server, TOKEN).status, 200);
    let rotate = |args: &[&str]| {
        let out = command(&home, NOW, args).output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };

    let (code, said) = rotate(&["web", "rotate-token"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("--yes"), "{said}");
    assert_eq!(stored(&home), TOKEN);

    let (code, said) = rotate(&["web", "rotate-token", "--yes"]);
    assert_eq!(code, Some(0), "{said}");
    let new = stored(&home);
    assert_ne!(new, TOKEN);
    assert!(!said.contains(TOKEN) && !said.contains(&new), "{said}");
    assert!(said.contains("careerbrew open"), "{said}");
    // The running server reads the new token: no restart.
    assert_eq!(overview(&server, TOKEN).status, 401);
    let old = [cookie(&server, TOKEN), site("same-origin")];
    assert_eq!(ask(&server, "GET", "/api/session", &old, "").status, 401);
    assert_eq!(overview(&server, &new).status, 200);
}

#[test]
fn rotate_token_runs_from_the_web_app_only_when_confirmed() {
    let home = home("");
    let server = serve(&home, NOW);
    let run = |body: &str| {
        let path = "/api/actions/web.rotate-token";
        ask(&server, "POST", path, &[token(TOKEN)], body)
    };

    let refused = run(r#"{"values":{}}"#);
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert!(refused.body.contains("confirm"), "{}", refused.body);
    assert_eq!(stored(&home), TOKEN);

    let done = run(r#"{"values":{},"confirm":true}"#);
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(done.json()["exit"], 0, "{}", done.body);
    assert!(!done.body.contains(TOKEN), "{}", done.body);
    assert_ne!(stored(&home), TOKEN);
    assert_eq!(overview(&server, TOKEN).status, 401);
}

#[test]
fn the_token_expires_after_web_token_max_days() {
    let home = home("web_token_max_days: 7\n");
    // Day 6 of 7: still signed in, and the cookie ends with the token.
    let server = serve(&home, "2026-10-07T09:00:00+00:00");
    assert_eq!(overview(&server, TOKEN).status, 200);
    let set = ask(&server, "POST", "/api/session", &[token(TOKEN)], "");
    let cookie_line = set.header("Set-Cookie").unwrap_or_default();
    assert!(cookie_line.contains("Max-Age=86400;"), "{cookie_line}");
    assert_eq!(stored(&home), TOKEN);
    drop(server);

    let server = serve(&home, "2026-10-08T09:00:00+00:00");
    let late = overview(&server, TOKEN);
    assert_eq!(late.status, 401);
    let error = late.json()["error"].as_str().unwrap().to_owned();
    assert!(
        error.contains("expired") && error.contains("careerbrew open"),
        "{error}"
    );
    let old = [cookie(&server, TOKEN), site("same-origin")];
    assert_eq!(ask(&server, "GET", "/api/session", &old, "").status, 401);
}

#[test]
fn the_max_age_setting_is_validated() {
    let home = home("");
    for bad in ["0", "366"] {
        let out = command(&home, NOW, &["config", "set", "web_token_max_days", bad])
            .output()
            .unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad}: {said}");
        assert!(said.contains("1 to 365"), "{bad}: {said}");
    }
    let saved = std::fs::read_to_string(home.data.join("settings.yaml")).unwrap();
    assert!(!saved.contains("web_token_max_days"), "{saved}");
}

#[test]
fn the_sign_in_page_button_opens_a_signed_in_tab_without_returning_the_token() {
    let home = home("");
    let (browser, links) = fake_browser(&home);
    let server = serve_with(&home, NOW, &[("BROWSER", &browser)]);
    let open =
        |headers: &[String], body: &str| ask(&server, "POST", "/api/session/open", headers, body);

    let reply = open(&[site("same-origin")], r#"{"view":"week"}"#);
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert!(!reply.body.contains(TOKEN));
    let port = server.1;
    assert_eq!(
        lines(&links),
        [format!("http://127.0.0.1:{port}/#/week&token={TOKEN}")]
    );
    assert_eq!(open(&[], "").status, 403, "no Sec-Fetch-Site");
    for other in ["cross-site", "same-site", "none"] {
        assert_eq!(open(&[site(other)], "").status, 403, "{other}");
    }
    let rebound = [site("same-origin"), "Host: evil.example.com".to_owned()];
    assert_eq!(open(&rebound, "").status, 403);
    assert_eq!(lines(&links).len(), 1, "no other site can open tabs");
    open(&[site("same-origin")], r#"{"view":"../../etc"}"#);
    assert_eq!(
        lines(&links)[1],
        format!("http://127.0.0.1:{port}/#/today&token={TOKEN}")
    );
}

/// No browser opens: the page gets the fix, and the log keeps no content.
#[test]
fn a_sign_in_button_that_opens_no_browser_answers_409_and_logs_a_refusal() {
    let home = home("");
    // No `xdg-open` or `open` to fall back on.
    let envs = [("BROWSER", "/bin/false"), ("PATH", "/nonexistent")];
    let server = serve_with(&home, NOW, &envs);
    let reply = ask(
        &server,
        "POST",
        "/api/session/open",
        &[site("same-origin")],
        "",
    );
    assert_eq!(reply.status, 409, "{}", reply.body);
    assert!(reply.body.contains("careerbrew open"), "{}", reply.body);
    assert!(!reply.body.contains(TOKEN));
    let refused = events(&home)
        .iter()
        .any(|row| row["event"] == "web.session" && row["route"] == "open" && row["code"] == 409);
    assert!(refused, "{:?}", events(&home));
}

#[test]
fn the_sign_in_page_button_makes_a_new_token_when_the_old_one_expired() {
    let home = home("");
    let (browser, links) = fake_browser(&home);
    let server = serve_with(&home, "2026-12-01T09:00:00+00:00", &[("BROWSER", &browser)]);
    let reply = ask(
        &server,
        "POST",
        "/api/session/open",
        &[site("same-origin")],
        "",
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    let new = stored(&home);
    assert_ne!(new, TOKEN);
    assert!(lines(&links)[0].ends_with(&format!("&token={new}")));
    assert_eq!(overview(&server, &new).status, 200);
}

/// `serve` into a pipe never prints the token; it names the way to sign in.
#[test]
fn serve_prints_no_token_into_a_pipe() {
    let home = home("");
    let server = serve(&home, NOW);
    assert!(server.2.contains("127.0.0.1"), "{}", server.2);
    assert!(server.2.contains("careerbrew open"), "{}", server.2);
    assert!(
        !server.2.contains(TOKEN) && !server.2.contains("token="),
        "{}",
        server.2
    );
}

#[test]
fn web_token_events_are_content_free() {
    let home = home("");
    let (browser, _) = fake_browser(&home);
    // No stored token: the server writes the first one.
    std::fs::remove_file(token_file(&home)).unwrap();
    let server = serve_with(&home, NOW, &[("BROWSER", &browser)]);
    let first = stored(&home);
    ask(&server, "POST", "/api/session", &[token(&first)], "");
    let signed = [cookie(&server, &first), site("same-origin")];
    ask(&server, "GET", "/api/session", &signed, "");
    ask(&server, "GET", "/api/session", &[site("cross-site")], "");
    ask(
        &server,
        "POST",
        "/api/session/open",
        &[site("same-origin")],
        "",
    );
    let done = command(&home, NOW, &["web", "rotate-token", "--yes"])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");

    let rows = events(&home);
    let has = |event: &str, route: Value, status: &str| {
        rows.iter()
            .any(|row| row["event"] == event && row["route"] == route && row["status"] == status)
    };
    for (route, status) in [
        ("set", "ok"),
        ("restore", "ok"),
        ("restore", "refused"),
        ("open", "ok"),
    ] {
        assert!(
            has("web.session", json!(route), status),
            "{route} {status}: {rows:?}"
        );
    }
    for status in ["first", "request"] {
        assert!(has("web.token", Value::Null, status), "{status}: {rows:?}");
    }
    let text = serde_json::to_string(&rows).unwrap();
    assert!(!text.contains(&first) && !text.contains(&stored(&home)));
}
