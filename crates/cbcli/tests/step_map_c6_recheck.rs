//! Part C of the unit test map (#2088): checks for the
//! question recheck besides `step_map_c4_review.rs`: the stored record, the
//! command's stdio and time limit, and each GitHub request. Synthetic data.

#[path = "port_home/deadline.rs"]
mod deadline;
mod port_home;

use port_home::{Home, BIN};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CLOCK: &str = "2026-11-03T12:00:00-05:00";
const TOKEN: &str = "SYNTHETIC-REVIEW-394";

/// Runs the binary with a stdin pipe, so an inherited stdio is not /dev/null.
fn run(home: &Home, envs: &[(&str, &str)], args: &[&str]) -> (i32, String) {
    let out = Command::new(BIN)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("CAREERBREW_NOW", CLOCK)
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .envs(envs.iter().copied())
        .stdin(Stdio::piped())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.code().unwrap_or(-1), text)
}

fn add(home: &Home, envs: &[(&str, &str)], recheck: &str) {
    let args = [
        "day",
        "question",
        "add",
        "/careerbrew",
        "synthetic?",
        "--recheck",
        recheck,
    ];
    let (code, out) = run(home, envs, &args);
    assert_eq!(code, 0, "{out}");
}

fn recheck(home: &Home, envs: &[(&str, &str)]) -> Value {
    let (code, out) = run(home, envs, &["day", "question", "recheck", "--json"]);
    assert_eq!(code, 0, "{out}");
    serde_json::from_str(&out).unwrap()
}

/// The only stored question of the day.
fn stored(home: &Home) -> Value {
    let day: Value = serde_json::from_str(&home.read("day/work-2026-11-03.json")).unwrap();
    assert_eq!(day["questions"].as_array().unwrap().len(), 1);
    day["questions"][0].clone()
}

fn program(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_command_recheck_stores_the_command_and_gives_it_no_stdio() {
    let command = "fixture-review 'two words' > not-a-shell";
    for closed in [false, true] {
        let home = Home::new(&[]);
        let bin = home.base.join("bin");
        fs::create_dir(&bin).unwrap();
        // Exit 9 unless stdin, stdout and stderr are all /dev/null.
        program(
            &bin.join("fixture-review"),
            "/usr/bin/perl -e 'for (*STDIN, *STDOUT, *STDERR) { exit 9 unless (stat $_)[6] == (stat \"/dev/null\")[6] }' || exit 9\nexit $(cat \"$HOME/code\")",
        );
        fs::write(home.base.join("code"), "0").unwrap();
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let envs = [("PATH", path.as_str())];
        add(&home, &envs, command);
        fs::write(home.base.join("code"), if closed { "1" } else { "0" }).unwrap();

        let result = recheck(&home, &envs);

        let question = stored(&home);
        assert_eq!(question["recheck"], command);
        assert_eq!(
            !question["closed"].as_str().unwrap().is_empty(),
            closed,
            "{question}"
        );
        if closed {
            assert_eq!(result["dropped"][0]["why"], "recheck: closed (exit 1)");
        } else {
            assert_eq!(result["ask"][0]["state"], "open", "{result}");
        }
    }
}

/// The command check has Python's 120 s limit. The script ends by itself
/// after 200 s, so a lost limit fails instead of hanging.
#[test]
fn a_hung_command_recheck_ends_unknown_after_120_seconds() {
    deadline::in_child(&["day", "question", "recheck", "--json"], |limit| {
        assert_eq!(limit, Duration::from_secs(120));
        limit / 30
    });
    let home = Home::new(&[]);
    let script = home.base.join("fixture-review");
    program(&script, "[ -e \"$HOME/hang\" ] && exec sleep 200\nexit 0");
    add(&home, &[], script.to_str().unwrap());
    fs::write(home.base.join("hang"), "").unwrap();

    let started = Instant::now();
    let (code, out, _) = deadline::run(&home, CLOCK, &[]);
    assert_eq!(code, 0, "{out}");
    let result: Value = serde_json::from_str(&out).unwrap();
    let took = started.elapsed();

    assert_eq!(result["ask"][0]["state"], "unknown", "{result}");
    assert!(
        took >= Duration::from_secs(115) / 30 && took < Duration::from_secs(170) / 30,
        "{took:?}"
    );
    assert_eq!(stored(&home)["closed"], "");
}

/// A certificate for this machine, signed by a CA that the binary is told of.
fn test_tls(dir: &Path) -> Arc<rustls::ServerConfig> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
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

/// The next answers (status, body, delay) and the requests that came in.
#[derive(Default)]
struct Script {
    answers: Vec<(u64, String, Duration)>,
    seen: Vec<(String, bool)>,
    replacement: Option<(std::path::PathBuf, String)>,
}

/// An HTTPS GitHub that answers from the script, then with 403.
fn origin(tls: Arc<rustls::ServerConfig>, script: Arc<Mutex<Script>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let connection = rustls::ServerConnection::new(tls.clone()).unwrap();
            let mut stream = rustls::StreamOwned::new(connection, stream);
            let mut reader = BufReader::new(&mut stream);
            let (mut head, mut line) = (String::new(), String::new());
            while reader.read_line(&mut line).unwrap_or(0) > 2 {
                head += &std::mem::take(&mut line);
            }
            let first = head.lines().next().unwrap_or_default().to_owned();
            let values: Vec<_> = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| value.trim())
                .collect();
            let auth = values == [format!("Bearer {TOKEN}")];
            let (status, body, delay) = {
                let mut script = script.lock().unwrap();
                script.seen.push((first, auth));
                if let Some((path, replacement)) = script.replacement.take() {
                    let mut day: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                    day["questions"][0]["recheck"] = json!(replacement);
                    fs::write(path, day.to_string()).unwrap();
                }
                match script.answers.is_empty() {
                    true => (403, String::new(), Duration::ZERO),
                    false => script.answers.remove(0),
                }
            };
            std::thread::sleep(delay);
            // The client may be gone by now.
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.conn.send_close_notify();
            let _ = stream.flush();
        }
    });
    address
}

/// Each recorded case sends exactly its requests, with the token, after one
/// secret read. Then an answer later than 30 s is not used.
#[test]
fn a_review_recheck_reads_the_secret_once_and_sends_the_recorded_requests() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/review-pr-recheck/cases.json"
    ))
    .unwrap();
    let certs = tempfile::tempdir().unwrap();
    let script = Arc::new(Mutex::new(Script::default()));
    let api = origin(test_tls(certs.path()), script.clone());
    let local = |text: &str| text.replace("https://github.com", "https://127.0.0.1");
    let pr = local(fixture["pr_url"].as_str().unwrap());
    let connectors = format!(
        "connectors:\n- {{kind: github, api: 'https://{api}', token: 'op://synthetic/item/token'}}\n"
    );
    let home_of = || {
        let home = Home::new(&[("work/connectors.yaml", &connectors)]);
        let bin = home.base.join("bin");
        fs::create_dir(&bin).unwrap();
        program(
            &bin.join("op"),
            &format!("echo \"$*\" >> \"$HOME/op.log\"\necho {TOKEN}"),
        );
        home
    };
    let ca = certs.path().join("ca.pem");
    let envs_of = |home: &Home| {
        [
            ("PATH", format!("{}/bin:/usr/bin:/bin", home.base.display())),
            ("SSL_CERT_FILE", ca.display().to_string()),
            ("NO_PROXY", "*".to_owned()),
        ]
    };
    let ask = |home: &Home, answers: Vec<(u64, String, Duration)>, changed: Option<&str>| {
        let envs = envs_of(home);
        let envs: Vec<_> = envs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        script.lock().unwrap().answers.clear();
        add(home, &envs, &format!("careerbrew:review-pr {pr}"));
        fs::remove_file(home.base.join("op.log")).unwrap();
        *script.lock().unwrap() = Script {
            answers,
            seen: Vec::new(),
            replacement: changed.map(|url| {
                (
                    home.data.join("day/work-2026-11-03.json"),
                    format!("careerbrew:review-pr {}", local(url)),
                )
            }),
        };
        let result = recheck(home, &envs);
        let reads = fs::read_to_string(home.base.join("op.log")).unwrap();
        assert_eq!(reads, "read op://synthetic/item/token\n");
        result
    };
    for case in fixture["cases"].as_array().unwrap() {
        let changed = case["before_return_replace_recheck"].as_str();
        let name = case["id"].as_str().unwrap();
        let calls = case["calls"].as_array().unwrap();
        let answers = calls
            .iter()
            .map(|call| {
                let status = call["error"]["status"].as_u64().unwrap_or(200);
                (status, local(&call["body"].to_string()), Duration::ZERO)
            })
            .collect();
        let home = home_of();
        let result = ask(&home, answers, changed);
        if let Some(url) = changed {
            assert_eq!(calls.len(), 1);
            assert_eq!(result["ask"][0]["state"], "unknown");
            assert_eq!(
                stored(&home)["recheck"],
                format!("careerbrew:review-pr {}", local(url))
            );
        }
        let wanted: Vec<_> = calls
            .iter()
            .map(|call| {
                let url = call["url"].as_str().unwrap();
                let path = url.strip_prefix("https://api.github.com").unwrap();
                (format!("GET {path} HTTP/1.1"), true)
            })
            .collect();
        assert_eq!(script.lock().unwrap().seen, wanted, "{name}");
        let closed = case["outcome"] == "closed";
        assert_eq!(
            !stored(&home)["closed"].as_str().unwrap().is_empty(),
            closed,
            "{name}: {result}"
        );
    }
    let body = json!({"html_url": pr, "merged": false, "number": 41, "state": "closed"});
    let home = home_of();
    let started = Instant::now();
    let late = vec![(200, body.to_string(), Duration::from_secs(45))];
    let result = ask(&home, late, None);
    assert_eq!(result["ask"][0]["state"], "unknown", "{result}");
    assert!(started.elapsed() >= Duration::from_secs(28));
}
