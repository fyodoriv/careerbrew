//! Compare checkup's saved result and request bytes with the pinned answers
//! for escaped and non-ASCII hosts (#2327). Only loopback listeners run.
mod common;
#[path = "common/odd_record.rs"]
mod odd_record;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;
use port_home::{Home, BIN};

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

const NOW: &str = "2026-10-20T09:00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const LEDGER: &str = "work/projects.yaml";
const ADDED: &str = "http://pages.example.net/added";
const HELLO: &str =
    "HTTP/1.1 200 OK\r\nContent-Length: 17\r\nConnection: close\r\n\r\ndecided: chunked\n";
const NO_TUNNEL: &str = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n";
/// `{proxy}` is the address of the side's own server.
const PLAIN: &[(&str, &str)] = &[("http_proxy", "http://{proxy}")];
const TUNNEL: &[(&str, &str)] = &[("https_proxy", "http://{proxy}")];

/// The request line, `Host` and authorization lines of each request.
type Asked = Arc<Mutex<Vec<Vec<Vec<u8>>>>>;

/// A loopback server. It answers in turn and then repeats the last answer.
/// `{port}` in an answer is its own port.
fn server(answers: Vec<String>) -> (u16, Asked) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Asked::default();
    let seen = Arc::clone(&asked);
    std::thread::spawn(move || {
        for link in listener.incoming() {
            let mut link = link.unwrap();
            let mut reader = BufReader::new(link.try_clone().unwrap());
            let mut kept = Vec::new();
            for number in 0.. {
                let mut line = Vec::new();
                if reader.read_until(b'\n', &mut line).unwrap_or(0) == 0 || line == b"\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                let kept_names: [&[u8]; 3] = [b"host:", b"authorization:", b"proxy-authorization:"];
                if number == 0 || kept_names.iter().any(|name| lower.starts_with(name)) {
                    kept.push(line);
                }
            }
            // A connection with no request takes no answer of its own.
            let at = {
                let mut seen = seen.lock().unwrap();
                seen.push(kept);
                seen.iter()
                    .filter(|lines| !lines.is_empty())
                    .count()
                    .saturating_sub(1)
            };
            let answer = &answers[at.min(answers.len() - 1)];
            let _ = link.write_all(answer.replace("{port}", &port.to_string()).as_bytes());
        }
    });
    (port, asked)
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A project whose one saved `url` source is `saved`.
fn home(saved: &str) -> Home {
    let home = Home::new(&[SETTINGS]);
    let plugin = home.base.join("policy-plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\n\
         policy:\n  agent_may_read_business: true\n",
    )
    .unwrap();
    home.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "url", ADDED]);
    let ledger = home.read(LEDGER);
    assert!(ledger.contains(ADDED), "{ledger}");
    home.write(LEDGER, &ledger.replace(ADDED, saved));
    home
}

/// The status or stale reason the source keeps after a `checkup`.
fn checkup(home: &Home, mut command: Command, reference: bool, env: &[(&str, &str)]) -> String {
    let out = command
        .arg("checkup")
        .current_dir(repo())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_NOW", NOW)
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_NATIVE", if reference { "off" } else { "on" })
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(
        matches!(out.status.code(), Some(0 | 1)),
        "reference={reference}: {out:?}"
    );
    let text = home.read(LEDGER);
    let canon = careerbrew_vault::json_yaml::yaml_read(&text).unwrap();
    let ledger = careerbrew_setup::value::from_canon(&canon);
    let row = &ledger["projects"]["billing"]["sources"][0];
    row["stale_reason"]
        .as_str()
        .or_else(|| row["status"].as_str())
        .unwrap()
        .to_owned()
}

/// Sign the address templates and replies before assigning a loopback port.
fn same(saved: &str, env: &[(&str, &str)], answers: &[&str]) -> (String, Vec<Vec<Vec<u8>>>) {
    let run = |command, reference| {
        let (port, asked) = server(answers.iter().map(|a| (*a).to_owned()).collect());
        let home = home(&saved.replace("{port}", &port.to_string()));
        let address = format!("127.0.0.1:{port}");
        let env: Vec<(&str, String)> = env
            .iter()
            .map(|(name, value)| (*name, value.replace("{proxy}", &address)))
            .collect();
        let env: Vec<(&str, &str)> = env.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let row = checkup(&home, command, reference, &env).replace(&port.to_string(), "PORT");
        // Each side has its own port.
        let mut asked = asked.lock().unwrap().clone();
        // Python 3.12 opens the proxy before it refuses a tunnel host.
        asked.retain(|lines| !lines.is_empty());
        let asked = asked
            .iter()
            .map(|lines| {
                lines
                    .iter()
                    .map(|line| replaced(line, &port.to_string()))
                    .collect()
            })
            .collect::<Vec<Vec<Vec<u8>>>>();
        (row, asked)
    };
    let expected = oracle::answer(
        &oracle::next_case(),
        serde_json::json!([NOW, SETTINGS, saved, env, answers]),
        || serde_json::json!(run(odd_record::checkup(), true)),
    );
    let native = run(Command::new(BIN), false);
    assert_eq!(serde_json::json!(native), expected, "{saved} {env:?}");
    native
}

fn replaced(line: &[u8], port: &str) -> Vec<u8> {
    let at = line.windows(port.len()).position(|w| w == port.as_bytes());
    match at {
        Some(at) => [&line[..at], b"PORT", &line[at + port.len()..]].concat(),
        None => line.to_vec(),
    }
}

#[test]
fn an_odd_host_with_no_proxy_is_reached_as_python_reaches_it() {
    for (saved, sent) in [
        ("http://%31%32%37.0.0.1:{port}/plan", 1),
        ("http://%6Cocalhost:{port}/a/../{x}", 1),
        ("http://127.0.0.1%3A{port}/plan", 1),
        ("http://a%20b.invalid/plan", 0),
        ("http://a%0D%0Ab.invalid/plan", 0),
        ("http://a%FF.invalid/plan", 0),
        ("http://\u{ff45}.invalid/plan", 0),
        ("http://b%C3%BC..invalid/plan", 0),
        ("http://b\u{fc}cher.invalid/plan", 0),
        ("http://a.invalid%3Ax/plan", 0),
    ] {
        let (row, asked) = same(saved, &[], &[HELLO]);
        assert_eq!(asked.len(), sent, "{saved}: {row} {asked:?}");
    }
}

#[test]
fn an_odd_host_through_a_proxy_is_asked_as_python_asks() {
    for (saved, sent) in [
        ("http://%70ages.example.net/{plan}", 1),
        ("http://b%C3%BCcher.example.net/plan", 1),
        ("http://a%20b.example.net/plan", 1),
        ("http://b\u{fc}cher.example.net/{plan}", 0),
        ("http://a%0D%0Ab.example.net/plan", 0),
        ("http://a%FF.example.net/plan", 0),
    ] {
        let (row, asked) = same(saved, PLAIN, &[HELLO]);
        assert_eq!(asked.len(), sent, "{saved}: {row} {asked:?}");
    }
}

#[test]
fn a_tunnel_to_an_odd_host_is_asked_as_python_asks() {
    for (saved, sent) in [
        ("https://b\u{fc}cher.example.net/plan", 1),
        ("https://b%C3%BCcher.example.net/plan", 1),
        ("https://pages%2Eexample.net/{plan}", 1),
        ("https://fa\u{df}.example.net/plan", 1),
        ("https://a%20b.example.net/plan", 0),
        ("https://a%FF.example.net/plan", 0),
        ("https://%C2%80.example.net/plan", 0),
    ] {
        let (row, asked) = same(saved, TUNNEL, &[NO_TUNNEL]);
        assert_eq!(asked.len(), sent, "{saved}: {row} {asked:?}");
    }
}

/// The saved address, its `Location`, the proxy setting and the two lines of
/// each request.
type Case = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    Vec<[&'static [u8]; 2]>,
);

fn redirect(location: &str) -> String {
    format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n")
}

#[test]
fn a_redirect_to_an_odd_or_changed_address_is_followed_as_python_follows_it() {
    let first: &'static [u8] = b"GET /start HTTP/1.1\r\n";
    let local: &'static [u8] = b"Host: 127.0.0.1:PORT\r\n";
    let proxied: &'static [u8] = b"GET http://start.example.net/start HTTP/1.1\r\n";
    let started: &'static [u8] = b"Host: start.example.net\r\n";
    let cases: [Case; 7] = [
        (
            "http://127.0.0.1:{port}/start",
            "http://%6Cocalhost:{port}/next",
            &[],
            vec![
                [first, local],
                [b"GET /next HTTP/1.1\r\n", b"Host: localhost:PORT\r\n"],
            ],
        ),
        (
            "http://127.0.0.1:{port}/start",
            "/a/{next}",
            &[],
            vec![[first, local], [b"GET /a/{next} HTTP/1.1\r\n", local]],
        ),
        (
            "http://127.0.0.1:{port}/start",
            "/reports//today",
            &[],
            vec![[first, local], [b"GET /reports//today HTTP/1.1\r\n", local]],
        ),
        (
            "http://127.0.0.1:{port}/start",
            "reports//today",
            &[],
            vec![[first, local], [b"GET /reports/today HTTP/1.1\r\n", local]],
        ),
        (
            "http://127.0.0.1:{port}/start",
            "http://a%20b.invalid/",
            &[],
            vec![[first, local]],
        ),
        (
            "http://start.example.net/start",
            "http://b\u{fc}cher.example.net/next",
            PLAIN,
            vec![
                [proxied, started],
                [
                    b"GET http://b%C3%BCcher.example.net/next HTTP/1.1\r\n",
                    b"Host: b\xfccher.example.net\r\n",
                ],
            ],
        ),
        (
            "http://start.example.net/start",
            "http://%70ages.example.net/next",
            PLAIN,
            vec![
                [proxied, started],
                [
                    b"GET http://%70ages.example.net/next HTTP/1.1\r\n",
                    b"Host: pages.example.net\r\n",
                ],
            ],
        ),
    ];
    for (saved, location, env, want) in cases {
        let (row, asked) = same(saved, env, &[&redirect(location), HELLO]);
        assert_eq!(asked, want, "{location}: {row}");
    }
}

/// `NO_PROXY` names the host in another case, outside ASCII: both sides go
/// to the host itself, which does not resolve, and the proxy gets nothing.
#[test]
fn a_bypassed_odd_host_never_reaches_the_proxy() {
    let env = [PLAIN[0], ("NO_PROXY", "b\u{fc}cher.invalid")];
    for saved in [
        "http://B\u{dc}CHER.invalid/plan",
        "http://B%C3%9CCHER.invalid/plan",
    ] {
        let (row, asked) = same(saved, &env, &[HELLO]);
        assert!(asked.is_empty(), "{saved}: {row} {asked:?}");
    }
}

/// A redirect that would take a proxy password elsewhere is refused.
#[test]
fn a_refused_redirect_sends_the_proxy_password_nowhere_else() {
    let env = [("http_proxy", "http://someone:made-up@{proxy}")];
    let (row, asked) = same(
        "http://start.example.net/start",
        &env,
        &[&redirect("http://other.example.net/next"), HELLO],
    );
    assert_eq!(asked.len(), 1, "{row} {asked:?}");
    assert!(
        asked[0]
            .iter()
            .any(|line| line.starts_with(b"Proxy-Authorization: Basic ")),
        "{asked:?}"
    );
}

/// A redirect that would take a token to another server is refused: that
/// server gets no connection.
#[test]
fn a_refused_redirect_sends_the_token_nowhere_else() {
    let (other, followed) = server(vec![HELLO.to_owned()]);
    let (port, asked) = server(vec![redirect(&format!("http://127.0.0.1:{other}/next"))]);
    let error = careerbrew_sources::transport::Transport::Network { deadline: None }
        .get_as_urllib(
            &format!("http://127.0.0.1:{port}/start"),
            &[("Authorization", "Bearer made-up".to_owned())],
            None,
        )
        .unwrap_err();
    assert_eq!(error.class, "ConnectorError", "{error:?}");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains(&b"Authorization: Bearer made-up\r\n".to_vec()),
        "{asked:?}"
    );
    assert!(followed.lock().unwrap().is_empty());
}
