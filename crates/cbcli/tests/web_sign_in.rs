//! The web token and its sign-in cookie, asked of a running `careerbrew serve`
//! (#141, #2088). No Python runs. Synthetic data only.

mod common;
#[path = "common/web.rs"]
mod web;

use serde_json::{json, Value};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use web::*;

/// A tab opened before a restart keeps working, and a start never takes the
/// token from the environment into the server it launches.
#[test]
fn a_started_server_keeps_the_stored_token_across_a_restart() {
    for sealed in [false, true] {
        restart(sealed);
    }
}

fn restart(sealed: bool) {
    use careerbrew_vault::{store::Store, synthetic::key_for_data, MAGIC};
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let home = home(&format!("serve_port: {port}\n"));
    if sealed {
        let result = command(&home, NOW, &["data", "encrypt"]).output().unwrap();
        assert!(result.status.success(), "{result:?}");
    }
    let keys = |create| key_for_data(&home.data, std::path::Path::new(&home.key), create);
    let store = Store::new(&home.data, sealed, &keys);
    let read = |path: PathBuf| -> Option<Value> {
        let text = store.read_text(&path, None, false).ok()??;
        serde_json::from_str(&text).ok()
    };
    let saved_token = || {
        let record = read(token_file(&home)).unwrap();
        let token = record["token"].as_str().unwrap();
        if sealed {
            let raw = std::fs::read(token_file(&home)).unwrap();
            assert!(raw.starts_with(MAGIC));
            assert!(!raw
                .windows(token.len())
                .any(|part| part == token.as_bytes()));
        }
        token.to_owned()
    };
    let (browser, links) = fake_browser(&home);
    let open = || {
        let out = command(&home, NOW, &["open", "--view", "today"])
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
        assert!(
            said.contains(&format!("http://127.0.0.1:{port}/#/today")),
            "{said}"
        );
    };
    let pid = || {
        let state = read(home.data.join("day/web.json")).unwrap();
        assert!(
            state.get("token").is_none(),
            "web.json holds a token: {state}"
        );
        state["pid"].as_i64().unwrap().to_string()
    };
    // Stops whatever server is tracked, also when a check below fails.
    struct Stop<F: Fn() -> Option<Value>>(F);
    impl<F: Fn() -> Option<Value>> Drop for Stop<F> {
        fn drop(&mut self) {
            if let Some(pid) = (self.0)().and_then(|state| state["pid"].as_i64()) {
                let _ = Command::new("/bin/kill").arg(pid.to_string()).output();
            }
        }
    }
    let _stop = Stop(|| read(home.data.join("day/web.json")));
    let server = |port| {
        Server(
            Command::new("/usr/bin/true").spawn().unwrap(),
            port,
            String::new(),
        )
    };

    open();
    assert!(saved_token() == TOKEN);
    let first = pid();
    #[cfg(target_os = "linux")]
    {
        // Only the child of this synthetic home. Never print environment values.
        let child_env = std::fs::read(format!("/proc/{first}/environ")).unwrap();
        assert!(!child_env.is_empty());
        assert!(!child_env
            .split(|byte| *byte == 0)
            .any(|entry| entry.starts_with(b"CAREERBREW_SERVE_TOKEN=")));
        assert!(!child_env
            .windows(TOKEN.len())
            .any(|window| window == TOKEN.as_bytes()));
    }
    let tab = server(port);
    // An existing bookmark upgrades the old root cookie without a new link.
    let upgraded = ask(
        &tab,
        "GET",
        "/api/session",
        &[cookie(&tab, TOKEN), site("same-origin")],
        "",
    );
    let session = scoped_cookie(&upgraded, "/api/session");
    let proof = proof_header(&upgraded);
    assert!(upgraded
        .headers
        .iter()
        .any(|(_, line)| line.contains("Max-Age=0; Path=/;")));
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
    assert!(saved_token() == TOKEN);
    let restore = || {
        ask(
            &tab,
            "GET",
            "/api/session",
            &[session.clone(), proof.clone(), site("same-origin")],
            "",
        )
    };
    let restored = restore();
    assert_eq!(restored.status, 200);
    let headers = [token(restored.json()["token"].as_str().unwrap())];
    let practice = || ask(&tab, "GET", "/exercises", &headers, "");
    assert_eq!(practice().status, 200);
    // A server that was given the token keeps it after a rotation.
    let rotated = command(&home, NOW, &["web", "rotate-token", "--yes"])
        .output()
        .unwrap();
    assert!(rotated.status.success(), "{rotated:?}");
    assert_eq!(overview(&tab, TOKEN).status, 401, "the server kept a copy");
    assert_eq!(restore().status, 401);
    assert_eq!(practice().status, 401);
    assert_eq!(overview(&tab, &saved_token()).status, 200);
    let opened = lines(&links);
    assert_eq!(opened.len(), 2);
    let want = format!("http://127.0.0.1:{port}/#/today&token={TOKEN}");
    assert!(opened == [want.clone(), want]);
    for name in ["events.jsonl", "web.log"] {
        let log = std::fs::read_to_string(home.data.join("logs").join(name)).unwrap_or_default();
        assert!(!log.contains(TOKEN), "{name} holds the token");
        assert!(!log.contains(&saved_token()), "{name} holds the new token");
    }
}

fn scoped_cookie(reply: &Reply, path: &str) -> String {
    let attribute = format!("Path={path}");
    let line = reply
        .headers
        .iter()
        .find(|(name, line)| {
            name.eq_ignore_ascii_case("Set-Cookie")
                && line.split("; ").any(|part| part == attribute)
        })
        .unwrap_or_else(|| panic!("missing cookie for {path}"))
        .1
        .as_str();
    assert!(line.ends_with("; HttpOnly; SameSite=Strict"));
    assert!(!line.contains(TOKEN));
    format!("Cookie: {}", line.split(';').next().unwrap())
}

fn proof_header(reply: &Reply) -> String {
    let proof = reply
        .header("X-Careerbrew-Proof")
        .expect("missing origin proof");
    assert!(!proof.is_empty() && !proof.contains(TOKEN));
    format!("X-Careerbrew-Proof: {proof}")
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
    // Intentional difference from Python (#3064). Even a matching path
    // on a second port receives only one of the two required credentials.
    let session = scoped_cookie(&reply, "/api/session");
    let proof = proof_header(&reply);
    assert!(reply
        .header("Set-Cookie")
        .unwrap()
        .contains("; Max-Age=2505600; "));
    let restore = |headers: &[String]| ask(&server, "GET", "/api/session", headers, "");
    for half in [&session, &proof] {
        assert_eq!(restore(&[half.clone(), site("same-origin")]).status, 401);
        assert_eq!(
            ask(&server, "GET", "/exercises", std::slice::from_ref(half), "").status,
            401
        );
    }
    let value = session.split_once('=').unwrap().1;
    assert_eq!(overview(&server, value).status, 401);
    assert_eq!(
        restore(&[session.clone(), format!("X-Careerbrew-Proof: {value}")]).status,
        401
    );
    assert_eq!(restore(&[session, proof, site("same-origin")]).status, 200);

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
    assert!(reply.json() == json!({"token": TOKEN}));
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
    assert!(cookie_line.contains("Max-Age=86400;"));
    assert_eq!(stored(&home), TOKEN);

    // The same server, with the token now 7 days old. A start would renew it.
    store(&home, TOKEN, "2026-09-30T09:00:00+00:00");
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
    let (browser, marker) = fake_browser(&home);
    let canary = "synthetic browser failure";
    std::fs::write(
        &browser,
        format!(
            "#!/bin/sh\necho tried > '{}'\necho '{canary}' >&2\nexit 1\n",
            marker.display()
        ),
    )
    .unwrap();
    let errors = home.home.join("server-errors.log");
    let mut serving = command(&home, NOW, &["serve", "--port", "0"]);
    serving
        .env("BROWSER", browser)
        .env("PATH", "/nonexistent")
        .stderr(std::fs::File::create(&errors).unwrap());
    let server = start(serving);
    let reply = ask(
        &server,
        "POST",
        "/api/session/open",
        &[site("same-origin")],
        "",
    );
    assert_eq!(reply.status, 409, "{}", reply.body);
    assert_eq!(lines(&marker), ["tried"]);
    assert!(!std::fs::read_to_string(errors).unwrap().contains(canary));
    assert!(!reply.body.contains(canary));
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
    let server = serve_with(&home, NOW, &[("BROWSER", &browser)]);
    assert_eq!(stored(&home), TOKEN, "the start renewed a fresh token");
    store(&home, TOKEN, "2026-08-01T09:00:00+00:00");
    assert_eq!(overview(&server, TOKEN).status, 401);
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

#[test]
fn a_folder_at_the_token_path_answers_500_and_logs_its_class() {
    let home = home("");
    let (browser, opened) = fake_browser(&home);
    let errors = home.home.join("server-errors.log");
    let mut serving = command(&home, NOW, &["serve", "--port", "0"]);
    serving
        .env("BROWSER", &browser)
        .stderr(std::fs::File::create(&errors).unwrap());
    let server = start(serving);
    // A folder where the token file belongs: the next token cannot be saved.
    std::fs::remove_file(token_file(&home)).unwrap();
    std::fs::create_dir(token_file(&home)).unwrap();

    let same = [site("same-origin")];
    let reply = ask(&server, "POST", "/api/session/open", &same, "");
    assert_eq!(reply.status, 500, "{}", reply.body);
    let said = reply.json()["error"].as_str().unwrap().to_owned();
    assert_eq!(
        said,
        "server error: the sign-in token cannot be read or saved, so check the data folder"
    );
    assert_eq!(lines(&opened), Vec::<String>::new());
    let failures: Vec<(String, String, String)> = events(&home)
        .iter()
        .filter(|row| row["status"] == "error")
        .map(|row| {
            let text = |key: &str| row[key].as_str().unwrap_or("").to_owned();
            (text("event"), text("route"), text("error"))
        })
        .collect();
    assert_eq!(
        failures,
        [(
            "web.api".into(),
            "session".into(),
            "isadirectoryerror".into()
        )]
    );
    let printed = std::fs::read_to_string(&errors).unwrap();
    assert!(
        printed.contains("session open failed: IsADirectoryError"),
        "{printed}"
    );
    assert!(!printed.contains(TOKEN), "{printed}");
}

#[test]
fn every_route_that_needs_the_token_answers_500_when_it_cannot_be_read() {
    let home = home("");
    let server = serve(&home, NOW);
    std::fs::remove_file(token_file(&home)).unwrap();
    std::fs::create_dir(token_file(&home)).unwrap();
    let asked = [
        ("GET", "/api/overview", token(TOKEN), "overview"),
        ("POST", "/api/config", token(TOKEN), "config"),
        ("POST", "/api/session", token(TOKEN), "session"),
        ("GET", "/api/session", cookie(&server, TOKEN), "session"),
    ];
    for (method, path, header, _) in &asked {
        let headers = [header.clone(), site("same-origin")];
        let reply = ask(&server, method, path, &headers, "{}");
        assert_eq!(reply.status, 500, "{method} {path}: {}", reply.body);
        assert!(reply.body.contains("server error: "), "{}", reply.body);
    }
    let logged: Vec<String> = events(&home)
        .iter()
        .filter(|row| row["event"] == "web.api" && row["status"] == "error")
        .map(|row| {
            assert_eq!(row["error"], "isadirectoryerror", "{row}");
            row["route"].as_str().unwrap().to_owned()
        })
        .collect();
    let routes: Vec<&str> = asked.iter().map(|row| row.3).collect();
    assert_eq!(logged, routes);
}

/// Makes a folder read-only, and writable again when the test ends.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(path: PathBuf) -> Self {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o555)).unwrap();
        Self(path)
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn a_token_that_cannot_be_saved_answers_500_and_logs_an_error_event() {
    let mut home = home("");
    let canary = "synthetic-private-folder-840";
    let data = home.data.with_file_name(canary);
    std::fs::rename(&home.data, &data).unwrap();
    home.data = data;
    let (browser, opened) = fake_browser(&home);
    let errors = home.home.join("server-errors.log");
    let mut serving = command(&home, NOW, &["serve", "--port", "0"]);
    serving
        .env("BROWSER", &browser)
        .stderr(std::fs::File::create(&errors).unwrap());
    let server = start(serving);
    // No token file and a lock that opens: only the save can fail.
    std::fs::write(home.data.join("day/web.lock"), "").unwrap();
    std::fs::remove_file(token_file(&home)).unwrap();
    let _held = ReadOnly::new(home.data.join("day"));
    let made = || {
        events(&home)
            .iter()
            .filter(|row| row["event"] == "web.token")
            .count()
    };
    let before = made();

    let same = [site("same-origin")];
    let reply = ask(&server, "POST", "/api/session/open", &same, "");
    assert_eq!(reply.status, 500, "{}", reply.body);
    assert!(!reply.body.contains(canary));
    assert!(reply
        .headers
        .iter()
        .all(|(name, value)| !name.contains(canary) && !value.contains(canary)));
    assert_eq!(
        reply.json()["error"],
        "server error: the sign-in token cannot be read or saved, so check the data folder"
    );
    assert_eq!(lines(&opened), Vec::<String>::new());
    assert_eq!(made(), before, "an unsaved token was logged as made");
    assert!(!token_file(&home).exists());
    let printed = std::fs::read_to_string(errors).unwrap();
    assert!(printed.contains("session open failed: PermissionError"));
    assert!(!printed.contains(canary));
    let session: Vec<_> = events(&home)
        .into_iter()
        .filter(|row| row["event"] == "web.api" && row["route"] == "session")
        .collect();
    assert_eq!(session.len(), 1);
    assert_eq!(session[0]["status"], "error");
    assert_eq!(session[0]["error"], "permissionerror");
    assert!(!session[0].to_string().contains(canary));
}

#[test]
fn an_infinite_token_age_answers_500_on_a_view_and_400_on_a_write() {
    let home = home("web_token_max_days: .inf\n");
    let server = serve(&home, NOW);
    let reply = overview(&server, TOKEN);
    assert_eq!(reply.status, 500, "{}", reply.body);
    let failed = events(&home)
        .iter()
        .any(|row| row["event"] == "web.api" && row["error"] == "overflowerror");
    assert!(failed, "{:?}", events(&home));
    assert!(reply.body.contains("web_token_max_days"), "{}", reply.body);

    for path in ["/api/config", "/api/session"] {
        let reply = ask(&server, "POST", path, &[token(TOKEN)], "{}");
        assert_eq!(reply.status, 400, "{path}: {}", reply.body);
        assert!(reply.body.contains("web_token_max_days"), "{}", reply.body);
    }
}

/// `int()` refuses \x1c to \x1f, which `str.strip` removes: the default age
/// holds. A no-break space is whitespace to both, so the saved age holds.
#[test]
fn a_token_age_with_a_separator_control_is_the_default_age() {
    for (saved, max_age, days) in [
        ("\\x1c365", 2_505_600, 30),
        ("\\x1f365", 2_505_600, 30),
        ("\\xa0365", 31_449_600, 365),
    ] {
        let home = home(&format!("web_token_max_days: \"{saved}\"\n"));
        let server = serve(&home, NOW);
        let set = ask(&server, "POST", "/api/session", &[token(TOKEN)], "");
        let line = set.header("Set-Cookie").unwrap_or_default();
        assert!(
            line.contains(&format!("Max-Age={max_age};")),
            "{saved}: incorrect cookie lifetime"
        );
        let out = command(&home, NOW, &["web", "rotate-token", "--yes"])
            .output()
            .unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        assert!(
            said.contains(&format!("lasts {days} days")),
            "{saved}: {said}"
        );
    }
}

#[test]
fn a_warmed_view_that_fails_before_writing_is_one_failed_view_and_a_500() {
    let home = home("");
    // Work reads the quiet date. The other warm views only need project links.
    let work = home.data.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("projects.yaml"),
        "projects:\n  synthetic: {sources: [], quiet_until: synthetic-bad-date}\n",
    )
    .unwrap();
    let server = serve(&home, NOW);
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while ask(&server, "GET", "/api/ping", &[token(TOKEN)], "").json()["warm"] != "done" {
        assert!(std::time::Instant::now() < deadline, "the warm never ended");
        std::thread::sleep(Duration::from_millis(100));
    }
    let warms: Vec<Value> = events(&home)
        .into_iter()
        .filter(|row| row["event"] == "web.warm")
        .collect();
    assert_eq!(warms.len(), 1, "{warms:?}");
    assert_eq!(warms[0]["status"], "fail");
    assert_eq!(warms[0]["failed"], 1);
    assert!(!warms[0].to_string().contains("synthetic-bad-date"));
    for key in ["views", "rebuilt", "failed", "ms"] {
        assert!(warms[0][key].is_u64(), "{key}");
    }
    let warm = warms[0].as_object().unwrap();
    assert!(warm.keys().all(|key| {
        matches!(
            key.as_str(),
            "ts" | "v" | "event" | "status" | "views" | "rebuilt" | "failed" | "ms"
        )
    }));
    let reply = ask(&server, "GET", "/api/work", &[token(TOKEN)], "");
    assert_eq!(reply.status, 500, "{}", reply.body);
}

/// The desktop panel starts the server without any browser and reads only the
/// plain address. The server it leaves behind keeps neither override.
#[test]
fn a_desktop_start_prints_the_plain_address_and_opens_no_browser() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let home = home(&format!("serve_port: {port}\n"));
    let (browser, links) = fake_browser(&home);
    let out = command(&home, NOW, &["open"])
        .env("BROWSER", &browser)
        .env("CAREERBREW_DESKTOP_OPEN", "1")
        .output()
        .unwrap();
    let state = std::fs::read_to_string(home.data.join("day/web.json")).unwrap();
    let state: Value = serde_json::from_str(&state).unwrap();
    let pid = state["pid"].as_i64().unwrap().to_string();
    let environment = std::fs::read(format!("/proc/{pid}/environ"));
    let _ = Command::new("/bin/kill").arg(&pid).output();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("http://127.0.0.1:{port}/\n")
    );
    assert!(lines(&links).is_empty());
    if cfg!(target_os = "linux") {
        let environment = environment.unwrap();
        for name in ["BROWSER=", "CAREERBREW_DESKTOP_OPEN="] {
            assert!(!environment
                .split(|byte| *byte == 0)
                .any(|entry| entry.starts_with(name.as_bytes())));
        }
    }
}

/// A tab gets the token only after the desktop daemon reports the owner's
/// approval, and only from this app's own page.
#[test]
fn a_desktop_tab_signs_in_only_after_the_daemon_approves_it() {
    use sha2::{Digest, Sha256};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let home = home("");
    // A short path: a Unix socket name has a small length limit.
    let user = tempfile::Builder::new()
        .prefix("cb")
        .tempdir_in("/tmp")
        .unwrap();
    let server = serve_with(&home, NOW, &[("HOME", user.path().to_str().unwrap())]);
    let tab = format!("X-Careerbrew-Tab: {}", "ab".repeat(32));
    let pair = |headers: &[String]| ask(&server, "POST", "/api/desktop/pair", headers, "{}");
    let own = [site("same-origin"), tab.clone()];
    assert_eq!(pair(&own).status, 404, "no daemon");

    let dir = user.path().join(".local/state/careerbrew/desktop");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let root = home.data.canonicalize().unwrap();
    let id = format!("{:x}", Sha256::digest(root.as_os_str().as_bytes()));
    let listener = UnixListener::bind(dir.join(format!("p3-{}.sock", &id[..16]))).unwrap();
    let port = server.1;
    let daemon = std::thread::spawn(move || {
        for reply in [
            r#"{"ok":true,"code":"0123456789"}"#,
            r#"{"ok":true,"approved":true}"#,
        ] {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(request["op"], "pair");
            assert_eq!(request["root"], &id[..32]);
            assert_eq!(request["port"], port);
            writeln!(reader.get_mut(), "{reply}").unwrap();
        }
    });

    assert_eq!(
        pair(std::slice::from_ref(&tab)).status,
        403,
        "no Sec-Fetch-Site"
    );
    assert_eq!(pair(&[site("cross-site"), tab.clone()]).status, 403);
    let rebound = [
        site("same-origin"),
        tab.clone(),
        "Host: evil.example.com".to_owned(),
    ];
    assert_eq!(pair(&rebound).status, 403);
    assert_eq!(pair(&[site("same-origin")]).status, 400, "no tab secret");
    let waiting = pair(&own);
    assert_eq!(waiting.status, 200, "{}", waiting.body);
    assert_eq!(waiting.json()["code"], "0123456789");
    assert!(!waiting.body.contains(TOKEN));
    let approved = pair(&own);
    assert_eq!(approved.json()["token"], TOKEN);
    daemon.join().unwrap();
    scoped_cookie(&approved, "/api/session");
    proof_header(&approved);
    let list = ask(&server, "POST", "/api/desktop/sessions", &[], "{}");
    assert_eq!(list.status, 401, "the other routes need the token");
}
