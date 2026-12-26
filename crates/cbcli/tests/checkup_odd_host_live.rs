//! A host with a `%xx` code or a letter outside ASCII, sent by `checkup` and
//! by the running Python: the same request and the same row (#2327). Local
//! listeners only. Deleted with the Python code (#304).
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

/// The request line and the `Host` line of each request, byte for byte.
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
                if number == 0 || line.to_ascii_lowercase().starts_with(b"host:") {
                    kept.push(line);
                }
            }
            // The same request gets the same answer.
            let at = {
                let mut seen = seen.lock().unwrap();
                seen.push(kept);
                let mut different = seen.clone();
                different.dedup();
                different.len() - 1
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
fn checkup(home: &Home, python: bool, env: &[(&str, &str)]) -> String {
    let mut command = if python {
        let mut command = Command::new(repo().join(".venv/bin/python"));
        command.args(["-m", "careerbrew"]);
        command
    } else {
        Command::new(BIN)
    };
    let out = command
        .arg("checkup")
        .current_dir(repo())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_NOW", NOW)
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_NATIVE", if python { "off" } else { "on" })
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(
        matches!(out.status.code(), Some(0 | 1)),
        "python={python}: {out:?}"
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

/// Run both sides against their own server. `saved` and the proxy take its
/// port. Returns the row and the requests, which are equal.
fn same(saved: &str, proxy: Option<&str>, answers: &[&str]) -> (String, Vec<Vec<Vec<u8>>>) {
    let [python, native] = [true, false].map(|python| {
        let (port, asked) = server(answers.iter().map(|a| (*a).to_owned()).collect());
        let home = home(&saved.replace("{port}", &port.to_string()));
        let address = format!("http://127.0.0.1:{port}");
        let env = proxy.map(|name| [(name, address.as_str())]);
        let row = checkup(&home, python, env.as_ref().map_or(&[], |env| env));
        // Each side has its own port.
        let mut asked = asked.lock().unwrap().clone();
        // Native asks twice for a `Location` that `ureq` does not show.
        asked.dedup();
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
    });
    assert_eq!(native, python, "{saved} {proxy:?}");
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
        let (row, asked) = same(saved, None, &[HELLO]);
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
        let (row, asked) = same(saved, Some("http_proxy"), &[HELLO]);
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
        let (row, asked) = same(saved, Some("https_proxy"), &[NO_TUNNEL]);
        assert_eq!(asked.len(), sent, "{saved}: {row} {asked:?}");
    }
}

#[test]
fn a_redirect_to_an_odd_or_changed_address_is_followed_as_python_follows_it() {
    let to = |location: &str| {
        format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n")
    };
    for (first, location, proxy, sent) in [
        (
            "http://127.0.0.1:{port}/start",
            "http://%6Cocalhost:{port}/next",
            None,
            2,
        ),
        ("http://127.0.0.1:{port}/start", "/a/{next}", None, 2),
        (
            "http://127.0.0.1:{port}/start",
            "http://a%20b.invalid/",
            None,
            1,
        ),
        (
            "http://start.example.net/start",
            "http://b\u{fc}cher.example.net/next",
            Some("http_proxy"),
            2,
        ),
        (
            "http://start.example.net/start",
            "http://%70ages.example.net/next",
            Some("http_proxy"),
            2,
        ),
    ] {
        let answer = to(location);
        let (row, asked) = same(first, proxy, &[&answer, HELLO]);
        assert_eq!(asked.len(), sent, "{location}: {row} {asked:?}");
    }
}
