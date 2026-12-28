//! Part C of the unit test map (#2088): the question rechecks of #394 and the
//! midday review inventory. All data is made up. No Python runs.

mod port_home;

use careerbrew_sources::http::fixture_path;
use port_home::Home;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CLOCK: &str = "2026-11-03T12:00:00-05:00";
const CANARY: &str = "synthetic-private-review-question-394";
const TOKEN: &str = "SYNTHETIC-REVIEW-394";
const URL: &str = "https://github.com/example/review-demo/pull/41";
const DAY_FILE: &str = "day/work-2026-11-03.json";

fn sealed(files: &[(&str, &str)]) -> Home {
    let home = Home::new(files);
    fs::remove_file(home.data.join(".plaintext")).unwrap();
    home.ok(CLOCK, &["machine", "set", "personal"]);
    home.ok(CLOCK, &["data", "encrypt"]);
    home
}

fn add(home: &Home, envs: &[(&str, &str)], recheck: &str) -> String {
    let args = ["day", "question", "add", "/careerbrew", CANARY, "--recheck"];
    let (code, out, err) = home.run_with(CLOCK, envs, &[&args[..], &[recheck]].concat());
    assert_eq!(code, 0, "{out}{err}");
    let id = out.split_whitespace().find(|word| word.starts_with("q-"));
    id.unwrap_or_else(|| panic!("no id: {out}")).to_owned()
}

fn recheck(home: &Home, envs: &[(&str, &str)]) -> (String, Value) {
    let (code, out, err) = home.run_with(CLOCK, envs, &["day", "question", "recheck", "--json"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let value = serde_json::from_str(&out).unwrap();
    (out, value)
}

fn day_bytes(home: &Home) -> Vec<u8> {
    fs::read(home.data.join(DAY_FILE)).unwrap()
}

#[test]
fn a_command_recheck_keeps_its_words_and_the_sealed_day_file() {
    let command = "fixture-review 'two words' > not-a-shell";
    for closed in [false, true] {
        let home = sealed(&[]);
        let bin = home.base.join("bin");
        fs::create_dir(&bin).unwrap();
        let script = bin.join("fixture-review");
        let code = home.base.join("code");
        fs::write(
            &script,
            "#!/bin/sh\nprintf '[%s]' \"$@\" >> \"$HOME/args\"\nexit $(cat \"$HOME/code\")\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(&code, "0").unwrap();
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let envs = [("PATH", path.as_str())];
        let id = add(&home, &envs, command);
        fs::write(&code, if closed { "1" } else { "0" }).unwrap();
        fs::remove_file(home.base.join("args")).unwrap();
        let before = day_bytes(&home);

        let (out, result) = recheck(&home, &envs);

        assert!(!out.contains(CANARY) && !out.contains(command), "{out}");
        assert_eq!(result["checked"], 1);
        let (selected, other) = if closed {
            ("dropped", "ask")
        } else {
            ("ask", "dropped")
        };
        assert_eq!(result[selected].as_array().unwrap().len(), 1, "{out}");
        assert_eq!(result[other], json!([]));
        assert_eq!(result[selected][0]["id"], id.as_str());
        let args = fs::read_to_string(home.base.join("args")).unwrap();
        assert_eq!(args, "[two words][>][not-a-shell]", "one call, no shell");
        assert!(!home.base.join("not-a-shell").exists());
        let after = day_bytes(&home);
        assert!(before.starts_with(b"CBV1") && after.starts_with(b"CBV1"));
        assert_eq!(before == after, !closed);
        if closed {
            assert_eq!(result["dropped"][0]["why"], "recheck: closed (exit 1)");
            assert_eq!(recheck(&home, &envs).1["checked"], 0);
        } else {
            assert_eq!(result["ask"][0]["state"], "open");
            assert_eq!(result["ask"][0]["recheck"], "command");
        }
    }
}

/// The write end of a pipe, once the program reads it. No reader: a failure.
fn open_for_a_reader(pipe: &Path) -> fs::File {
    let until = Instant::now() + Duration::from_secs(60);
    let mut options = fs::OpenOptions::new();
    options.write(true).custom_flags(libc::O_NONBLOCK);
    loop {
        match options.open(pipe) {
            Ok(file) => return file,
            Err(error) => assert!(Instant::now() < until, "nothing read the answer: {error}"),
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn each_recorded_review_case_ends_closed_open_or_unknown() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/review-pr-recheck/cases.json"
    ))
    .unwrap();
    let pr = fixture["pr_url"].as_str().unwrap();
    let token = fixture["synthetic_token"].as_str().unwrap();
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["id"].as_str().unwrap();
        let home = sealed(&[(
            "work/connectors.yaml",
            "connectors:\n- {kind: github, token: 'env:FIXTURE_REVIEW_AUTH'}\n",
        )]);
        let http = home.base.join("http");
        fs::create_dir(&http).unwrap();
        let envs = [
            ("CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap()),
            ("FIXTURE_REVIEW_AUTH", token),
        ];
        let id = add(&home, &envs, &format!("careerbrew:review-pr {pr}"));
        let mut answers: Vec<(PathBuf, String)> = Vec::new();
        for call in case["calls"].as_array().unwrap() {
            let file = fixture_path(&http, call["url"].as_str().unwrap(), ".json").unwrap();
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let body = match call.get("error") {
                Some(error) => json!({"__status": error["status"]}),
                None => call["body"].clone(),
            };
            answers.push((file, body.to_string()));
        }
        let changed = case["before_return_replace_recheck"].as_str();
        let before = day_bytes(&home);
        let mut replaced = None;
        let (out, result) = match changed {
            None => {
                for (file, body) in &answers {
                    fs::write(file, body).unwrap();
                }
                recheck(&home, &envs)
            }
            // The answer is a pipe: the question changes while the read waits.
            Some(other) => std::thread::scope(|scope| {
                let (file, body) = (answers[0].0.clone(), &answers[0].1);
                assert!(Command::new("mkfifo")
                    .arg(&file)
                    .status()
                    .unwrap()
                    .success());
                let (home_ref, envs_ref, id_ref) = (&home, &envs, &id);
                let writer = scope.spawn(move || {
                    let mut pipe = open_for_a_reader(&file);
                    let new = add(home_ref, envs_ref, &format!("careerbrew:review-pr {other}"));
                    assert_eq!(&new, id_ref, "{name}: the same question");
                    let saved = day_bytes(home_ref);
                    pipe.write_all(body.as_bytes()).unwrap();
                    saved
                });
                let answer = recheck(&home, &envs);
                replaced = Some(writer.join().unwrap());
                answer
            }),
        };
        let outcome = case["outcome"].as_str().unwrap();
        let closed = outcome == "closed";
        assert_eq!(result["checked"], 1, "{name}");
        let (selected, other) = if closed {
            ("dropped", "ask")
        } else {
            ("ask", "dropped")
        };
        assert_eq!(
            result[selected].as_array().unwrap().len(),
            1,
            "{name}: {out}"
        );
        assert_eq!(result[other], json!([]), "{name}: {out}");
        assert_eq!(result[selected][0]["id"], id.as_str(), "{name}");
        if !closed {
            assert_eq!(result["ask"][0]["state"], outcome, "{name}: {out}");
            assert_eq!(result["ask"][0]["recheck"], "review-pr", "{name}");
        }
        let after = day_bytes(&home);
        assert!(after.starts_with(b"CBV1"), "{name}");
        assert_eq!(after == replaced.unwrap_or(before), !closed, "{name}");
        for private in [CANARY, "github.com", "fixture-reviewer", token] {
            assert!(!out.contains(private), "{name}: {out}");
        }
    }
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

type Seen = Arc<Mutex<Vec<(usize, String, bool)>>>;

/// An HTTPS origin. `/destination` answers 200; other paths give `reply`.
fn origin(
    index: usize,
    tls: Arc<rustls::ServerConfig>,
    seen: Seen,
    reply: Arc<Mutex<String>>,
    body: String,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let connection = rustls::ServerConnection::new(tls.clone()).unwrap();
            let mut stream = rustls::StreamOwned::new(connection, stream.unwrap());
            let mut reader = BufReader::new(&mut stream);
            let (mut head, mut line) = (String::new(), String::new());
            while reader.read_line(&mut line).unwrap() > 2 {
                head += &std::mem::take(&mut line);
            }
            let values: Vec<_> = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| value.trim())
                .collect();
            let auth = values == [format!("Bearer {TOKEN}")];
            let first = head.lines().next().unwrap().to_owned();
            let status = match first.contains(" /destination ") {
                true => "200 OK".to_owned(),
                false => reply.lock().unwrap().clone(),
            };
            seen.lock().unwrap().push((index, first, auth));
            let length = body.len();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            )
            .unwrap();
            stream.conn.send_close_notify();
            let _ = stream.flush();
        }
    });
    address
}

// Run in a fresh process so the test CA belongs only to this client.
#[test]
fn review_transport_reports_the_status_or_the_direct_body() {
    use careerbrew_sources::transport::Transport;
    if let Ok(url) = std::env::var("SYNTHETIC_REVIEW_ENDPOINT") {
        let result = Transport::Network { deadline: None }.get_json_no_redirect(
            &url,
            &[("Authorization", format!("Bearer {TOKEN}"))],
            None,
        );
        let status: u16 = std::env::var("SYNTHETIC_REVIEW_STATUS")
            .unwrap()
            .parse()
            .unwrap();
        if status == 200 {
            assert_eq!(result.unwrap(), json!({"result":"synthetic-ok"}));
        } else {
            assert_eq!(result.unwrap_err().status, Some(status));
        }
        return;
    }
    let certs = tempfile::tempdir().unwrap();
    let tls = test_tls(certs.path());
    let seen = Seen::default();
    let reply = Arc::new(Mutex::new(String::new()));
    let [first, other] = [0, 1].map(|i| {
        origin(
            i,
            tls.clone(),
            seen.clone(),
            reply.clone(),
            json!({"result":"synthetic-ok"}).to_string(),
        )
    });
    for status in [302, 307, 403, 200] {
        *reply.lock().unwrap() = match status {
            302 => format!("302 Found\r\nLocation: https://{other}/destination"),
            307 => format!("307 Temporary Redirect\r\nLocation: https://{first}/destination"),
            403 => "403 Forbidden".into(),
            _ => "200 OK".into(),
        };
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "review_transport_reports_the_status_or_the_direct_body",
            ])
            .env_clear()
            .env("SSL_CERT_FILE", certs.path().join("ca.pem"))
            .env("NO_PROXY", "*")
            .env(
                "SYNTHETIC_REVIEW_ENDPOINT",
                format!("https://{first}/review"),
            )
            .env("SYNTHETIC_REVIEW_STATUS", status.to_string())
            .output()
            .unwrap();
        assert!(child.status.success(), "{child:?}");
        assert_eq!(
            std::mem::take(&mut *seen.lock().unwrap()),
            [(0, "GET /review HTTP/1.1".to_owned(), true)]
        );
    }
}

#[test]
fn a_review_read_takes_a_direct_answer_and_follows_no_redirect() {
    let certs = tempfile::tempdir().unwrap();
    let tls = test_tls(certs.path());
    let pr = "https://127.0.0.1/example/review-demo/pull/41";
    // Every answer says "closed", so a followed redirect or a 403 read as
    // an answer would drop the question.
    let body = json!({"html_url": pr, "merged": false, "number": 41, "state": "closed"});
    let (seen, reply) = (Seen::default(), Arc::new(Mutex::new(String::new())));
    let [first, second] = [0, 1].map(|index| {
        let (seen, reply) = (seen.clone(), reply.clone());
        origin(index, tls.clone(), seen, reply, body.to_string())
    });
    let connectors = format!(
        "connectors:\n- {{kind: github, api: 'https://{first}', token: 'env:FIXTURE_REVIEW_AUTH'}}\n"
    );
    let ca = certs.path().join("ca.pem");
    let envs = [
        ("SSL_CERT_FILE", ca.to_str().unwrap()),
        ("NO_PROXY", "*"),
        ("FIXTURE_REVIEW_AUTH", TOKEN),
    ];
    let cross = format!("302 Found\r\nLocation: https://{second}/destination");
    let same = format!("307 Temporary Redirect\r\nLocation: https://{first}/destination");
    for (status, closed) in [
        (cross.as_str(), false),
        (same.as_str(), false),
        ("200 OK", true),
        ("403 Forbidden", false),
    ] {
        let home = sealed(&[("work/connectors.yaml", &connectors)]);
        // `add` reads once too, and refuses a question that is closed already.
        *reply.lock().unwrap() = "403 Forbidden".to_owned();
        let id = add(&home, &envs, &format!("careerbrew:review-pr {pr}"));
        *reply.lock().unwrap() = status.to_owned();
        seen.lock().unwrap().clear();
        let before = day_bytes(&home);
        let (out, result) = recheck(&home, &envs);
        assert_eq!(result["checked"], 1, "{status}");
        let request = "GET /repos/example/review-demo/pulls/41 HTTP/1.1";
        let requests = [(0, request.to_owned(), true)];
        assert_eq!(*seen.lock().unwrap(), requests, "{status}");
        if closed {
            assert_eq!(result["dropped"][0]["id"], id.as_str(), "{status}: {out}");
        } else {
            assert_eq!(result["dropped"], json!([]), "{status}: {out}");
            assert_eq!(result["ask"][0]["id"], id.as_str(), "{status}");
            assert_eq!(result["ask"][0]["state"], "unknown", "{status}: {out}");
            assert_eq!(result["ask"][0]["recheck"], "review-pr", "{status}: {out}");
            assert_eq!(day_bytes(&home), before, "{status}");
        }
        for private in [CANARY, TOKEN, "example/review-demo", &first, &second] {
            assert!(!out.contains(private), "{status}: {out}");
        }
    }
}

fn ready() -> Value {
    json!({"url": URL, "owned": true, "open": true, "draft": false, "checks_green": true,
        "mergeable": true, "threads_resolved": true, "reviewer_requested": false,
        "review_submitted": false})
}

fn with(key: &str, value: Value) -> Value {
    let mut row = ready();
    row[key] = value;
    row
}

/// A home with a made-up inventory, read by a plugin step or an owner step.
struct Review {
    home: Home,
    now: std::cell::Cell<&'static str>,
}

const FIRST_DAY: &str = "2026-11-04T15:00:00+00:00";

impl Review {
    fn new(owner_step: bool, permission: &[&str]) -> Self {
        let settings = "timezone: Etc/UTC\nnotify_events: false\n";
        let home = Home::new(&[("settings.yaml", settings)]);
        let inventory = home.base.join("inventory.json");
        // The command leaves a mark, so a run without permission shows.
        let script = home.base.join("inventory.sh");
        let body = format!(
            "#!/bin/sh\necho ran >> '{}'\ncat '{}'\n",
            home.base.join("ran").display(),
            inventory.display()
        );
        fs::write(&script, body).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let command = script.display().to_string();
        if owner_step {
            let step = format!(
                "{settings}work_steps:\n- step: /owner-review\n  review_ask_cycle: {command}\n"
            );
            home.write("settings.yaml", &step);
        } else {
            let plugin = home.base.join("review-plugin");
            fs::create_dir(&plugin).unwrap();
            fs::write(
                plugin.join("careerbrew-plugin.yaml"),
                format!("name: review-plugin\nversion: 1.0.0\nwork_steps:\n- step: /review-prs\n  review_ask_cycle: {command}\n"),
            )
            .unwrap();
            let args = ["plugin", "add", plugin.to_str().unwrap()];
            home.ok(FIRST_DAY, &[&args[..], permission].concat());
        }
        Self {
            home,
            now: FIRST_DAY.into(),
        }
    }

    /// One watch pass. The live feed has no source here, so the exit is not 0.
    fn pass(&self, complete: bool, rows: &[Value], envs: &[(&str, &str)]) -> (String, Value) {
        let inventory = json!({"complete": complete, "pull_requests": rows});
        fs::write(self.home.base.join("inventory.json"), inventory.to_string()).unwrap();
        let args = ["day", "loop", "pass", "--json"];
        let (_, out, err) = self.home.run_with(self.now.get(), envs, &args);
        let value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}{err}"));
        (out, value)
    }

    /// The open questions of every day.
    fn questions(&self) -> Vec<Value> {
        let mut open = Vec::new();
        for day in ["2026-11-04", "2026-11-05"] {
            let path = self.home.data.join(format!("day/work-{day}.json"));
            let text = fs::read_to_string(path).unwrap_or_default();
            let value: Value = serde_json::from_str(&text).unwrap_or_default();
            open.extend(value["questions"].as_array().cloned().unwrap_or_default());
        }
        open.retain(|q| q["closed"] == "");
        open
    }
}

/// GitHub's answers for the open pull request, with these asked reviewers.
fn github(review: &Review, reviewers: &[&str]) -> Vec<(&'static str, String)> {
    review.home.write(
        "work/connectors.yaml",
        "connectors:\n- {kind: github, token: 'env:FIXTURE_REVIEW_AUTH'}\n",
    );
    let http = review.home.base.join("http");
    let api = "https://api.github.com/repos/example/review-demo/pulls/41";
    let asked: Vec<Value> = reviewers
        .iter()
        .map(|name| json!({"login": name, "type": "User"}))
        .collect();
    let body = json!({"html_url": URL, "merged": false, "number": 41, "state": "open",
        "requested_reviewers": asked, "requested_teams": [],
        "user": {"login": "me", "type": "User"}});
    for (url, body) in [
        (api.to_owned(), body),
        (format!("{api}/reviews?per_page=100"), json!([])),
    ] {
        let file = fixture_path(&http, &url, ".json").unwrap();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body.to_string()).unwrap();
    }
    vec![
        (
            "CAREERBREW_HTTP_FIXTURES",
            http.to_str().unwrap().to_owned(),
        ),
        ("FIXTURE_REVIEW_AUTH", TOKEN.to_owned()),
    ]
}

fn borrowed<'a>(envs: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    envs.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

fn step<'a>(result: &'a Value, name: &str) -> &'a Value {
    let rows = result["steps"].as_array().unwrap();
    rows.iter().find(|row| row["step"] == name).unwrap()
}

#[test]
fn a_ready_pull_request_is_offered_once_over_days_and_closed_on_a_review_request() {
    let review = Review::new(false, &["--allow-exec"]);
    review.pass(true, &[with("checks_green", json!(false))], &[]);
    assert_eq!(review.questions(), Vec::<Value>::new());
    let (out, result) = review.pass(true, &[ready(), ready()], &[]);
    assert_eq!(step(&result, "/review-prs")["result"], "ok");
    assert!(!out.contains(URL), "{out}");
    let first = review.questions();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["recheck"], format!("careerbrew:review-pr {URL}"));
    assert_eq!(first[0]["source"], "plugin:review-plugin");

    review.now.set("2026-11-05T15:00:00+00:00");
    let envs = github(&review, &[]);
    let args = ["day", "question", "recheck", "--json"];
    let envs = borrowed(&envs);
    let (_, out, err) = review.home.run_with(review.now.get(), &envs, &args);
    let checked: Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}{err}"));
    assert_eq!(checked["ask"][0]["state"], "open", "{out}");
    let shouted = with("url", json!(URL.replace("/example/", "/EXAMPLE/")));
    review.pass(true, &[shouted], &envs);
    let repeated = review.questions();
    assert_eq!(repeated.len(), 1, "no second offer");
    assert_eq!(repeated[0]["id"], first[0]["id"]);
    assert_eq!(repeated[0]["createdAt"], first[0]["createdAt"]);

    let envs = github(&review, &["pat"]);
    review.pass(true, &[], &borrowed(&envs));
    assert_eq!(review.questions(), Vec::<Value>::new());
}

#[test]
fn a_missing_or_wrong_fact_makes_no_offer() {
    let review = Review::new(false, &["--allow-exec"]);
    let fields = ready().as_object().unwrap().clone();
    for (field, value) in fields.iter().filter(|(field, _)| *field != "url") {
        let mut missing = ready();
        missing.as_object_mut().unwrap().remove(field);
        review.pass(true, &[missing], &[]);
        assert_eq!(review.questions(), Vec::<Value>::new(), "no {field}");
        let wrong = with(field, json!(!value.as_bool().unwrap()));
        review.pass(true, &[wrong], &[]);
        assert_eq!(review.questions(), Vec::<Value>::new(), "wrong {field}");
    }
    review.pass(true, &[ready()], &[]);
    assert_eq!(review.questions().len(), 1, "the same home does offer");
}

#[test]
fn an_incomplete_inventory_or_a_plugin_without_permission_makes_no_offer() {
    let review = Review::new(false, &["--allow-exec"]);
    let (_, result) = review.pass(false, &[ready()], &[]);
    assert_eq!(step(&result, "/review-prs")["result"], "failed");
    assert_eq!(review.questions(), Vec::<Value>::new());
    assert!(review.home.base.join("ran").exists());

    let blocked = Review::new(false, &[]);
    let (_, result) = blocked.pass(true, &[ready()], &[]);
    assert_eq!(step(&result, "/review-prs")["result"], "blocked");
    assert_eq!(blocked.questions(), Vec::<Value>::new());
    assert!(!blocked.home.base.join("ran").exists(), "nothing was read");
}

#[test]
fn a_question_made_by_hand_stays_the_only_one() {
    let review = Review::new(false, &["--allow-exec"]);
    review.pass(true, &[ready(), with("checks_green", json!(false))], &[]);
    assert_eq!(review.questions(), Vec::<Value>::new(), "rows disagree");
    let manual = json!({"day": "2026-11-04", "rows": [], "handled": {}, "questions": [{
        "id": "q-manual", "step": "/review-prs", "text": "Review this PR?", "options": [],
        "pick": "", "createdAt": FIRST_DAY, "recheck": format!("careerbrew:review-pr {URL}"),
        "source": "agent", "closed": "", "closedAt": ""}]});
    review
        .home
        .write("day/work-2026-11-04.json", &manual.to_string());
    review.pass(true, &[ready()], &[]);
    let only = review.questions();
    assert_eq!(only.len(), 1);
    assert_eq!(only[0]["id"], "q-manual");
}

#[test]
fn an_owner_step_offers_and_rechecks() {
    let review = Review::new(true, &[]);
    review.pass(true, &[ready()], &[]);
    let offer = review.questions();
    assert_eq!(offer.len(), 1);
    assert_eq!(offer[0]["source"], "owner");
    let envs = github(&review, &["pat"]);
    review.pass(true, &[ready()], &borrowed(&envs));
    assert_eq!(review.questions(), Vec::<Value>::new());
}

/// The row the visual seed pins (`xtask/src/bin/web-seed.rs`): at 120 ms the
/// saved review lists the watcher measure as done, at 780 ms as next.
#[test]
fn the_saved_review_follows_the_watcher_measure() {
    for (cpu, done) in [(120, true), (780, false)] {
        let state = format!(r#"{{"cpu_history": [{cpu}]}}"#);
        let home = Home::new(&[("day/watch.json", &state)]);
        home.ok(CLOCK, &["review"]);
        let reports: Vec<PathBuf> = fs::read_dir(home.data.join("out/reports"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                name.starts_with("review-") && name.ends_with(".json")
            })
            .collect();
        assert_eq!(reports.len(), 1, "{reports:?}");
        let saved: Value = serde_json::from_str(&fs::read_to_string(&reports[0]).unwrap()).unwrap();
        let summary = saved.get("summary").unwrap_or(&saved);
        let listed = |part: &str| {
            summary[part]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["id"] == "watcher_cpu_ms")
        };
        assert_eq!((listed("done"), listed("next")), (done, !done), "{cpu} ms");
    }
}

/// A question with a plain PR link (#118): what GitHub answers, and the
/// state, or None when the question is dropped.
#[test]
fn a_plain_pr_link_closes_when_the_asked_work_is_done() {
    const API: &str = "https://api.github.com/repos/example/review-demo/pulls/41";
    let pull = |state: &str| {
        json!({"html_url": URL, "number": 41, "state": state, "merged": state == "closed",
            "user": {"login": "fixture-author", "type": "User"}})
    };
    let review = |state: &str, at: &str| {
        json!([{"state": state, "submitted_at": at,
        "user": {"login": "fixture-owner", "type": "User"}}])
    };
    let after = "2026-11-03T18:00:00Z";
    let before = "2026-11-01T18:00:00Z";
    for (ask, pr, reviews, expected) in [
        ("Merge it?", Some(pull("closed")), json!([]), None),
        (
            "Review it?",
            Some(pull("open")),
            review("COMMENTED", after),
            None,
        ),
        (
            "Approve it?",
            Some(pull("open")),
            review("APPROVED", after),
            None,
        ),
        (
            "Approve it?",
            Some(pull("open")),
            review("COMMENTED", after),
            Some("agent"),
        ),
        (
            "Review it?",
            Some(pull("open")),
            review("APPROVED", before),
            Some("agent"),
        ),
        (
            "Merge after review?",
            Some(pull("open")),
            review("APPROVED", after),
            Some("agent"),
        ),
        (
            "Review and approve it?",
            Some(pull("open")),
            review("COMMENTED", after),
            Some("agent"),
        ),
        (
            "Review and approve it?",
            Some(pull("open")),
            review("CHANGES_REQUESTED", after),
            Some("agent"),
        ),
        ("Review it?", None, json!([]), Some("unknown")),
    ] {
        let home = sealed(&[(
            "work/connectors.yaml",
            "connectors:\n- {kind: github, token: 'env:FIXTURE_REVIEW_AUTH'}\n",
        )]);
        let http = home.base.join("http");
        fs::create_dir(&http).unwrap();
        let envs = [
            ("CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap()),
            ("FIXTURE_REVIEW_AUTH", TOKEN),
        ];
        let args = [
            "day",
            "question",
            "add",
            "/careerbrew",
            ask,
            "--recheck",
            URL,
        ];
        let (code, out, err) = home.run_with(CLOCK, &envs, &args);
        assert_eq!(code, 0, "{out}{err}");
        let answer = |url: &str, body: Value| {
            let file = fixture_path(&http, url, ".json").unwrap();
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, body.to_string()).unwrap();
        };
        answer(API, pr.unwrap_or_else(|| json!({"__status": 500})));
        answer(&format!("{API}/reviews?per_page=100"), reviews);
        answer(
            "https://api.github.com/user",
            json!({"login": "fixture-owner"}),
        );

        let (out, result) = recheck(&home, &envs);

        match expected {
            None => assert_eq!(result["ask"], json!([]), "{ask}: {out}"),
            Some(state) => assert_eq!(result["ask"][0]["state"], state, "{ask}: {out}"),
        }
        if expected == Some("unknown") {
            let why = result["ask"][0]["why"].as_str().unwrap();
            assert!(why.contains("could not read GitHub"), "{why}");
        }
        assert!(
            !out.contains(TOKEN) && !out.contains("fixture-owner"),
            "{out}"
        );
    }
}
