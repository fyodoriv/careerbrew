//! `jobs levels-sign-in` and the renewed sign-in of `jobs levels` against a
//! made-up levels.fyi on 127.0.0.1 (#414). A fake `security` is the Keychain
//! and a fake `BROWSER` notes the page. Synthetic data only.
mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// The `-i` line is read as the shell reads it.
const SECURITY: &str = r#"dir="$LEVELS_KEYCHAIN"
if [ "$1" = -i ]; then IFS= read -r line; set -f; eval "set -- $line"; fi
op=$1; shift
item=; value=
while [ $# -gt 0 ]; do
  case $1 in
    -s) item=$2; shift 2;;
    -a) shift 2;;
    -w) if [ $# -gt 1 ]; then value=$2; shift 2; else shift; fi;;
    *) shift;;
  esac
done
case $op in
  add-generic-password) printf %s "$value" > "$dir/$item";;
  find-generic-password) [ -f "$dir/$item.locked" ] && exit 51; [ -f "$dir/$item" ] || exit 44; cat "$dir/$item";;
  delete-generic-password)
    [ -f "$dir/$item.stuck" ] && exit 51
    [ -f "$dir/$item" ] || exit 44
    rm "$dir/$item"
    if [ -f "$dir/$item.locks" ]; then : > "$dir/$item.locked"; fi;;
esac"#;

const RESOURCE: &str = "https://mcp.levels.fyi/";
/// None of these may reach an output stream or an event.
const HIDDEN: [&str; 4] = [
    "synthetic-access",
    "synthetic-refresh",
    "synthetic-code",
    "canary-",
];
const ITEMS: [&str; 3] = ["levels-fyi", "levels-fyi-client", "levels-fyi-refresh"];
const SIGN_IN: [&str; 2] = ["jobs", "levels-sign-in"];
const REVOKE: [&str; 3] = ["jobs", "levels-sign-in", "--revoke"];
const SCAN: [&str; 3] = ["jobs", "levels", "ExampleCo"];

/// What the server saw: `METHOD /path`, the `authorization` header, the body.
type Seen = Arc<Mutex<Vec<(String, String, String)>>>;

struct Site {
    url: String,
    seen: Seen,
    /// The status of a code exchange, a renewal and a revocation.
    exchange: Arc<Mutex<u16>>,
    renew: Arc<Mutex<u16>>,
    revoke: Arc<Mutex<u16>>,
}

impl Site {
    fn calls(&self, line: &str) -> Vec<(String, String)> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|row| row.0 == line)
            .map(|row| (row.1.clone(), row.2.clone()))
            .collect()
    }
}

fn read_request(stream: &TcpStream) -> (String, String, String) {
    let mut reader = BufReader::new(stream);
    let (mut first, mut auth, mut length) = (String::new(), String::new(), 0);
    reader.read_line(&mut first).unwrap();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        if lower.starts_with("authorization:") {
            auth = line["authorization:".len()..].trim().to_owned();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let mut words = first.split_whitespace();
    let line = format!("{} {}", words.next().unwrap(), words.next().unwrap());
    (line, auth, String::from_utf8(body).unwrap())
}

fn bands() -> String {
    let reply = json!({"companies": [{"companySlug": "exampleco", "levels": [
        {"level": "L4", "secondaryLevelName": "Senior", "medianTotalCompensation": 212000}
    ]}]});
    let result = json!({"content": [{"type": "text", "text": reply.to_string()}]});
    format!(
        "event: message\ndata: {}\n\n",
        json!({"jsonrpc": "2.0", "id": 1, "result": result})
    )
}

fn site() -> Site {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let site = Site {
        url: url.clone(),
        seen: Seen::default(),
        exchange: Arc::new(Mutex::new(200)),
        renew: Arc::new(Mutex::new(200)),
        revoke: Arc::new(Mutex::new(200)),
    };
    let (seen, exchange) = (site.seen.clone(), site.exchange.clone());
    let (renew, revoke) = (site.renew.clone(), site.revoke.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = read_request(&stream);
            seen.lock().unwrap().push(request.clone());
            let (status, body) = match request.0.as_str() {
                "GET /.well-known/oauth-authorization-server" => (
                    200,
                    json!({
                        "issuer": url,
                        "authorization_endpoint": format!("{url}authorize"),
                        "token_endpoint": format!("{url}token"),
                        "registration_endpoint": format!("{url}register"),
                        "revocation_endpoint": format!("{url}revoke"),
                        "authorization_response_iss_parameter_supported": true,
                    })
                    .to_string(),
                ),
                "POST /register" => (201, json!({"client_id": "synthetic-client"}).to_string()),
                "POST /token" => {
                    let renewal = request.2.contains("grant_type=refresh_token");
                    let knob = if renewal { &renew } else { &exchange };
                    let status = *knob.lock().unwrap();
                    let turn = if renewal { 2 } else { 1 };
                    let body = if status == 200 {
                        json!({
                            "access_token": format!("synthetic-access-{turn}"),
                            "refresh_token": format!("synthetic-refresh-{turn}"),
                            "token_type": "Bearer", "expires_in": 3600,
                        })
                    } else {
                        let error = if status == 400 {
                            "invalid_grant"
                        } else {
                            "server_error"
                        };
                        json!({"error": error, "error_description": "canary-page-text synthetic-code"})
                    };
                    (status, body.to_string())
                }
                // RFC 7009: a revocation answers with no body.
                // A refused one may still send a page.
                "POST /revoke" => match *revoke.lock().unwrap() {
                    200 => (200, String::new()),
                    status => (status, "canary-page-text".to_owned()),
                },
                "POST /" => (200, bands()),
                _ => (404, String::new()),
            };
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nSet-Cookie: session=canary-cookie\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    site
}

fn home(id: &'static str, site: &Site, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    let browser = home._dir.path().join("fake-bin/browser");
    fake_tools(
        &mut home,
        &[
            ("security", SECURITY),
            ("browser", r#"printf '%s\n' "$1" >> "$LEVELS_PAGES""#),
        ],
    );
    let keychain = home._dir.path().join("keychain");
    std::fs::create_dir_all(&keychain).unwrap();
    let pages = home._dir.path().join("pages.log");
    for (key, value) in [
        ("LEVELS_KEYCHAIN", keychain.to_str().unwrap()),
        ("LEVELS_PAGES", pages.to_str().unwrap()),
        ("BROWSER", browser.to_str().unwrap()),
        ("CAREERBREW_LEVELS_URL", site.url.as_str()),
        ("USER", "synthetic"),
    ] {
        with_env(&mut home, key, value);
    }
    home
}

fn start(home: &Home, args: &[&str]) -> Child {
    let mut command = Command::new(BIN);
    command.args(args);
    base(&mut command, home);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command.spawn().unwrap()
}

/// (exit code, stdout, stderr), with nothing hidden in either stream.
fn finish(child: Child) -> (i32, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = child.wait_with_output().unwrap();
    let out = String::from_utf8(stdout).unwrap();
    let err = String::from_utf8(stderr).unwrap();
    for hidden in HIDDEN {
        assert!(!out.contains(hidden), "{out}");
        assert!(!err.contains(hidden), "{err}");
    }
    let code = status.code().unwrap();
    assert_ne!(code, 64, "handed to Python: {err}");
    (code, out, err)
}

fn run(home: &Home, args: &[&str]) -> (i32, String, String) {
    finish(start(home, args))
}

fn pages(home: &Home) -> Vec<String> {
    std::fs::read_to_string(home._dir.path().join("pages.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The page the `turn`th sign-in opened, once it has.
fn page(home: &Home, turn: usize) -> String {
    let start = Instant::now();
    loop {
        if let Some(url) = pages(home).get(turn) {
            return url.clone();
        }
        assert!(start.elapsed() < Duration::from_secs(60), "no page opened");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                out.push(u8::from_str_radix(&text[at + 1..at + 3], 16).unwrap());
                at += 2;
            }
            b'+' => out.push(b' '),
            byte => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8(out).unwrap()
}

/// A query or form field.
fn field(text: &str, name: &str) -> String {
    let query = text.split_once('?').map_or(text, |(_, query)| query);
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| decode(value))
        .unwrap_or_else(|| panic!("no {name} in {text}"))
}

/// Play the browser: follow the redirect of `page` with `state`.
fn answer(page: &str, state: &str, issuer: &str) -> String {
    let redirect = field(page, "redirect_uri");
    let host = redirect
        .strip_prefix("http://")
        .and_then(|rest| rest.strip_suffix("/callback"))
        .unwrap();
    assert!(host.starts_with("127.0.0.1:"), "{redirect}");
    let mut stream = TcpStream::connect(host).unwrap();
    write!(
        stream,
        "GET /callback?code=synthetic-code&state={state}&iss={issuer} HTTP/1.1\r\nHost: {host}\r\n\r\n"
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

fn sign_in(home: &Home, site: &Site) -> (String, i32, String, String) {
    let turn = pages(home).len();
    let child = start(home, &SIGN_IN);
    let page = page(home, turn);
    answer(&page, &field(&page, "state"), &site.url);
    let (code, out, err) = finish(child);
    (page, code, out, err)
}

fn item(home: &Home, name: &str) -> Option<String> {
    std::fs::read_to_string(home._dir.path().join("keychain").join(name)).ok()
}

/// The events, with nothing hidden in them.
fn events(home: &Home) -> Vec<Value> {
    let text = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    for hidden in HIDDEN {
        assert!(!text.contains(hidden), "{text}");
    }
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The statuses of one kind of event, in order.
fn statuses(home: &Home, name: &str) -> Vec<String> {
    events(home)
        .iter()
        .filter(|event| event["event"] == name)
        .map(|event| event["status"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_sign_in_keeps_the_tokens_and_each_scan_renews_them() {
    let site = site();
    let home = home("levels_sign_in", &site, &[(".plaintext", "")]);
    let (page, code, out, err) = sign_in(&home, &site);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("signed in to levels.fyi"), "{out}");
    // The page is also printed, for a machine that opens no browser.
    assert!(err.contains(&page), "{err}");
    assert!(
        page.starts_with(&format!("{}authorize?", site.url)),
        "{page}"
    );
    for (name, value) in [
        ("response_type", "code"),
        ("client_id", "synthetic-client"),
        ("code_challenge_method", "S256"),
        ("scope", "mcp"),
        ("resource", RESOURCE),
    ] {
        assert_eq!(field(&page, name), value, "{name}");
    }
    let register: Value = serde_json::from_str(&site.calls("POST /register")[0].1).unwrap();
    assert_eq!(
        register["redirect_uris"],
        json!([field(&page, "redirect_uri")])
    );
    assert_eq!(register["token_endpoint_auth_method"], "none");
    let token = site.calls("POST /token")[0].1.clone();
    assert_eq!(field(&token, "grant_type"), "authorization_code");
    assert_eq!(field(&token, "code"), "synthetic-code");
    assert_eq!(field(&token, "resource"), RESOURCE);
    assert_eq!(field(&token, "redirect_uri"), field(&page, "redirect_uri"));
    assert!(!token.contains("client_secret"));
    let verifier = field(&token, "code_verifier");
    assert!(verifier.len() >= 43, "{verifier}");
    let challenge = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        Sha256::digest(verifier.as_bytes()),
    );
    assert_eq!(field(&page, "code_challenge"), challenge);
    assert_eq!(item(&home, "levels-fyi").unwrap(), "synthetic-access-1");
    assert_eq!(
        item(&home, "levels-fyi-refresh").unwrap(),
        "synthetic-refresh-1"
    );
    assert_eq!(
        item(&home, "levels-fyi-client").unwrap(),
        "synthetic-client"
    );

    let (code, out, err) = run(&home, &SCAN);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("212,000 USD"), "{out}");
    let renewal = site.calls("POST /token")[1].1.clone();
    assert_eq!(field(&renewal, "grant_type"), "refresh_token");
    assert_eq!(field(&renewal, "refresh_token"), "synthetic-refresh-1");
    assert_eq!(field(&renewal, "client_id"), "synthetic-client");
    assert_eq!(field(&renewal, "resource"), RESOURCE);
    assert_eq!(site.calls("POST /")[0].0, "Bearer synthetic-access-2");
    // levels.fyi rotates the refresh token: the new one is kept.
    assert_eq!(
        item(&home, "levels-fyi-refresh").unwrap(),
        "synthetic-refresh-2"
    );
    assert_eq!(item(&home, "levels-fyi").unwrap(), "synthetic-access-2");

    // A saved reply needs no token and no request.
    let (code, ..) = run(&home, &SCAN);
    assert_eq!(code, 0);
    assert_eq!(site.calls("POST /token").len(), 2);
    assert_eq!(statuses(&home, "jobs.levels"), ["kept", "reused"]);
    assert_eq!(statuses(&home, "jobs.levels_sign_in"), ["login"]);
    assert!(events(&home)
        .iter()
        .any(|event| event["command"] == "jobs.levels-sign-in"));
}

#[test]
fn a_refused_renewal_asks_for_a_new_sign_in() {
    let site = site();
    let home = home("levels_refused_renewal", &site, &[(".plaintext", "")]);
    assert_eq!(sign_in(&home, &site).1, 0);
    for (status, said) in [
        (400, "careerbrew jobs levels-sign-in"),
        (500, "did not renew"),
    ] {
        *site.renew.lock().unwrap() = status;
        let (code, out, err) = run(&home, &SCAN);
        assert_eq!(code, 1, "{out}{err}");
        assert!(out.contains(said), "{out}");
    }
    assert_eq!(site.calls("POST /").len(), 0);
    assert_eq!(statuses(&home, "jobs.levels"), ["failed", "failed"]);
}

#[test]
fn a_refused_exchange_keeps_nothing() {
    let site = site();
    let home = home("levels_refused_exchange", &site, &[(".plaintext", "")]);
    for status in [400, 500] {
        *site.exchange.lock().unwrap() = status;
        let (_, code, out, err) = sign_in(&home, &site);
        assert_eq!(code, 1, "{out}{err}");
        assert!(out.contains("gave no token"), "{out}");
    }
    for name in ITEMS {
        assert_eq!(item(&home, name), None, "{name}");
    }
    assert!(events(&home)
        .iter()
        .all(|event| event["event"] != "jobs.levels_sign_in"));
}

#[test]
fn the_time_for_the_token_starts_at_the_answer_of_the_browser() {
    let site = site();
    let mut home = home("levels_slow_sign_in", &site, &[(".plaintext", "")]);
    with_env(&mut home, "CAREERBREW_LEVELS_SECONDS", "5");
    let child = start(&home, &SIGN_IN);
    let page = page(&home, 0);
    // The person takes longer than one request may.
    std::thread::sleep(Duration::from_secs(6));
    answer(&page, &field(&page, "state"), &site.url);
    let (code, out, err) = finish(child);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(item(&home, "levels-fyi").unwrap(), "synthetic-access-1");
}

/// Make the fake Keychain fail for one item: `locked`, `stuck` or `locks`.
fn knob(home: &Home, name: &str, kind: &str, on: bool) {
    let path = home._dir.path().join(format!("keychain/{name}.{kind}"));
    if on {
        std::fs::write(path, "").unwrap();
    } else {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn a_keychain_that_cannot_be_read_is_not_signed_out() {
    let site = site();
    let home = home("levels_locked_keychain", &site, &[(".plaintext", "")]);
    assert_eq!(sign_in(&home, &site).1, 0);
    for name in ["levels-fyi-refresh", "levels-fyi-client"] {
        knob(&home, name, "locked", true);
        for args in [&REVOKE[..], &SCAN[..]] {
            let (code, out, err) = run(&home, args);
            assert_eq!(code, 1, "{out}{err}");
            assert!(out.contains("cannot be read"), "{out}");
        }
        knob(&home, name, "locked", false);
    }
    assert!(site.calls("POST /revoke").is_empty());
    assert!(site.calls("POST /").is_empty());
    for name in ITEMS {
        assert!(item(&home, name).is_some(), "{name}");
    }
}

#[test]
fn a_removal_that_is_not_confirmed_ends_with_an_error() {
    let site = site();
    let home = home("levels_stuck_keychain", &site, &[(".plaintext", "")]);
    assert_eq!(sign_in(&home, &site).1, 0);
    for name in ITEMS {
        // The item stays, or the Keychain locks as the item goes.
        for (kind, said) in [("stuck", "still holds"), ("locks", "cannot be read")] {
            knob(&home, name, kind, true);
            let (code, out, err) = run(&home, &REVOKE);
            assert_eq!(code, 1, "{name} {kind}: {out}{err}");
            assert!(out.contains(said), "{out}");
            assert!(!out.contains("removed from the Keychain"), "{out}");
            knob(&home, name, kind, false);
            if kind == "locks" {
                knob(&home, name, "locked", false);
            }
            assert_eq!(sign_in(&home, &site).1, 0);
        }
    }
    let (code, out, err) = run(&home, &REVOKE);
    assert_eq!(code, 0, "{out}{err}");
    assert!(statuses(&home, "jobs.levels_sign_in").contains(&"ended".to_owned()));
}

#[test]
fn a_wrong_state_is_refused_and_each_try_has_its_own() {
    let site = site();
    let home = home("levels_wrong_state", &site, &[(".plaintext", "")]);
    let mut tries = Vec::new();
    for turn in 0..2 {
        let child = start(&home, &SIGN_IN);
        let page = page(&home, turn);
        answer(&page, "not-the-state", &site.url);
        let (code, out, err) = finish(child);
        assert_eq!(code, 1, "{out}{err}");
        // One answer only: the door is closed.
        let redirect = field(&page, "redirect_uri");
        let host = redirect.strip_prefix("http://").unwrap();
        assert!(TcpStream::connect(host.trim_end_matches("/callback")).is_err());
        tries.push((field(&page, "state"), field(&page, "code_challenge")));
    }
    assert_ne!(tries[0].0, tries[1].0);
    assert_ne!(tries[0].1, tries[1].1);
    assert_eq!(site.calls("POST /token").len(), 0);
    for name in ITEMS {
        assert_eq!(item(&home, name), None, "{name}");
    }
}

#[test]
fn revoke_removes_the_sign_in() {
    let site = site();
    let home = home("levels_revoke", &site, &[(".plaintext", "")]);
    for (status, said) in [(200, "revoked"), (401, "did not confirm")] {
        assert_eq!(sign_in(&home, &site).1, 0);
        *site.revoke.lock().unwrap() = status;
        let (code, out, err) = run(&home, &REVOKE);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains(said), "{out}");
        for name in ITEMS {
            assert_eq!(item(&home, name), None, "{name}");
        }
    }
    assert!(statuses(&home, "jobs.levels_sign_in").contains(&"ended".to_owned()));
    let sent = site.calls("POST /revoke")[0].1.clone();
    assert_eq!(field(&sent, "token"), "synthetic-refresh-1");
    assert_eq!(field(&sent, "client_id"), "synthetic-client");
    let (code, out, _) = run(&home, &REVOKE);
    assert_eq!(code, 0);
    assert!(out.contains("not signed in"), "{out}");
    assert_eq!(site.calls("POST /revoke").len(), 2);
}

#[test]
fn a_company_machine_starts_nothing() {
    let site = site();
    let home = home(
        "levels_sign_in_corporate",
        &site,
        &[("machine.yaml", "role: corporate\n")],
    );
    for args in [&SIGN_IN[..], &REVOKE[..]] {
        let (code, out, err) = run(&home, args);
        assert_ne!(code, 0, "{out}{err}");
    }
    assert!(site.seen.lock().unwrap().is_empty());
    assert!(pages(&home).is_empty());
    assert_eq!(item(&home, "levels-fyi-refresh"), None);
}
