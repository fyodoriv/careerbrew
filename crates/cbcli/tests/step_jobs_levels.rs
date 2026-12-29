//! `jobs levels <company>` against a made-up levels.fyi server on 127.0.0.1.
//! Synthetic data only.
mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::{Arc, Mutex};

use common::*;
use serde_json::{json, Value};

const PLAIN: (&str, &str) = (".plaintext", "");
const TOKEN: &str = "synthetic-levels-token";

/// One request the server saw: its head and its JSON body.
type Seen = Arc<Mutex<Vec<(String, Value, std::time::Instant)>>>;

/// Reads one whole request, head and body: a close with unread bytes can
/// reset the connection before the client has the reply.
fn read_request(stream: &TcpStream) -> (String, Vec<u8>) {
    let mut reader = BufReader::new(stream);
    let (mut head, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        head.push_str(&line);
    }
    let mut sent = vec![0; length];
    reader.read_exact(&mut sent).unwrap();
    (head, sent)
}

/// Answers each request with `status` and `body`. The reply is chunked and
/// closes without the last chunk, as levels.fyi does.
fn server(status: u16, body: String) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let seen = Seen::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (head, sent) = read_request(&stream);
            log.lock().unwrap().push((
                head,
                serde_json::from_slice(&sent).unwrap(),
                std::time::Instant::now(),
            ));
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n",
                body.len()
            )
            .unwrap();
        }
    });
    (url, seen)
}

/// The event stream of one tool result.
fn event(result: Value) -> String {
    format!(
        "event: message\ndata: {}\n\n",
        json!({"jsonrpc": "2.0", "id": 1, "result": result})
    )
}

fn bands() -> String {
    let level = |level: &str, name: Value, pay: Value| json!({"level": level, "secondaryLevelName": name, "medianTotalCompensation": pay});
    let reply = json!({"companies": [
        {"companySlug": "example-co", "levels": [
            level("L4", json!("Senior"), json!(212000)),
            level("L5", Value::Null, json!(301500.5)),
            level("L6", Value::Null, json!("unknown")),
        ]},
        {"companySlug": "empty-co", "levels": []},
    ]});
    event(json!({"content": [{"type": "text", "text": reply.to_string()}]}))
}

fn home(id: &'static str, url: &str, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    // No machine secret store is read: the default token is never there.
    fake_tools(&mut home, &[("security", "exit 44")]);
    with_env(&mut home, "CAREERBREW_LEVELS_URL", url);
    with_env(&mut home, "LEVELS_TOKEN", TOKEN);
    home
}

/// Run `jobs levels` on the live home: (exit code, stdout).
fn levels(home: &Home, args: &[&str]) -> (i32, String) {
    let mut command = Command::new(BIN);
    command.args(["jobs", "levels"]).args(args);
    base(&mut command, home);
    let done = command.output().unwrap();
    let error = String::from_utf8_lossy(&done.stderr);
    let code = done.status.code().unwrap();
    assert_ne!(code, 64, "handed to Python: {error}");
    (code, String::from_utf8(done.stdout).unwrap())
}

const WITH_TOKEN: [&str; 2] = ["--token", "env:LEVELS_TOKEN"];
const SHOWN: &str = "1 company with levels.fyi pay bands\n\
    example-co (united-states, software-engineer)\n\
    \x20 L4 Senior: 212,000 USD a year (median total pay)\n\
    \x20 L5: 301,500 USD a year (median total pay)\n";

fn saved(home: &Home) -> Option<Value> {
    let text = std::fs::read_to_string(home.data.join("jobs/pay-bands.json")).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

#[test]
fn overlapping_band_saves_keep_both_companies() {
    // Intentional difference from Python (#3137): hold the first writer's
    // jobs lock until the competing lookup has received its reply.
    let (url, seen) = server(200, bands().replace("example-co", "beta"));
    let home = home("levels-overlap", &url, &[PLAIN]);
    let path = home.data.join("jobs/pay-bands.json");
    let guard = careerbrew_vault::lock::acquire_parent(&path).unwrap();
    let mut command = Command::new(BIN);
    command
        .args(["jobs", "levels", "Beta", "--no-cache"])
        .args(WITH_TOKEN);
    base(&mut command, &home);
    let mut child = command.spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while seen.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::thread::sleep(std::time::Duration::from_millis(250));
    let overlapped = !seen.lock().unwrap().is_empty();
    let early = path.exists();
    std::fs::write(&path, r#"{"alpha":{"levels":[]}}"#).unwrap();
    drop(guard);
    assert!(child.wait().unwrap().success());
    assert!(
        overlapped,
        "Beta did not request bands while Alpha held the lock"
    );
    assert!(!early, "Beta wrote while Alpha held the lock");
    let map = saved(&home).unwrap();
    assert!(map["alpha"].is_object() && map["beta"].is_object(), "{map}");
}

#[test]
fn bands_are_fetched_saved_cached_and_shown() {
    let (url, seen) = server(200, bands());
    let home = home("levels-fetch", &url, &[PLAIN]);
    let args = ["Example Co", "Empty Co", WITH_TOKEN[0], WITH_TOKEN[1]];
    assert_eq!(levels(&home, &args), (0, SHOWN.to_owned()));
    {
        let seen = seen.lock().unwrap();
        let body = &seen[0].1;
        assert_eq!(body["params"]["name"], "get-salaries-by-company-level");
        assert_eq!(
            body["params"]["arguments"],
            json!({"jobFamilySlug": "software-engineer", "locationSlug": "united-states",
                   "companySlugs": ["example-co", "empty-co"]})
        );
    }
    let saved = saved(&home).unwrap();
    assert_eq!(saved.as_object().unwrap().len(), 1);
    assert_eq!(saved["example-co"]["levels"][1]["median"], 301500.5);

    assert_eq!(levels(&home, &args).0, 0);
    assert_eq!(seen.lock().unwrap().len(), 1, "a week's cache answers");
    let again = [
        "Example Co",
        "Empty Co",
        "--no-cache",
        WITH_TOKEN[0],
        WITH_TOKEN[1],
    ];
    assert_eq!(levels(&home, &again).0, 0);
    assert_eq!(seen.lock().unwrap().len(), 2);
    let bearer = format!("Authorization: Bearer {TOKEN}");
    for (head, body, _) in seen.lock().unwrap().iter() {
        assert!(head.lines().any(|line| line == bearer));
        assert!(!body.to_string().contains(TOKEN));
    }
    // With no company the saved bands show and levels.fyi is not called.
    assert_eq!(levels(&home, &[]), (0, SHOWN.to_owned()));
    assert_eq!(seen.lock().unwrap().len(), 2);

    let log = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap();
    assert!(log.contains("cli.run"), "{log}");
    assert!(!log.contains(TOKEN), "the token is never logged");
}

#[test]
fn six_companies_take_two_calls() {
    let (url, seen) = server(200, bands());
    let home = home("levels-batches", &url, &[PLAIN]);
    let args = ["a", "b", "c", "d", "e", "f", WITH_TOKEN[0], WITH_TOKEN[1]];
    assert_eq!(levels(&home, &args).0, 0);
    // The second call waits its turn: at most 18 calls a minute.
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let waited = requests[1].2.duration_since(requests[0].2);
    assert!(waited.as_millis() >= 3333, "{waited:?}");
    let (head, body, _) = &requests[0];
    assert!(head.starts_with("POST / HTTP/1.1"), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("accept: application/json, text/event-stream"),
        "{head}"
    );
    assert_eq!(
        (&body["jsonrpc"], &body["id"], &body["method"]),
        (&json!("2.0"), &json!(1), &json!("tools/call"))
    );
    let sizes: Vec<usize> = requests
        .iter()
        .map(|(_, body, _)| {
            assert_eq!(body["params"]["name"], "get-salaries-by-company-level");
            body["params"]["arguments"]["companySlugs"]
                .as_array()
                .unwrap()
                .len()
        })
        .collect();
    assert_eq!(sizes, [5, 1]);
}

#[test]
fn a_failed_call_says_why_and_saves_nothing() {
    let text = |text: &str| event(json!({"content": [{"type": "text", "text": text}]}));
    for (id, status, body, why) in [
        (
            "levels-401",
            401,
            "no".to_owned(),
            "did not accept the sign-in token",
        ),
        ("levels-429", 429, "no".to_owned(), "rate limit reached"),
        (
            "levels-503",
            503,
            "no".to_owned(),
            "levels.fyi answered HTTP 503",
        ),
        (
            "levels-error-text",
            200,
            "data: {\"error\": \"rate limited\"}\n".to_owned(),
            "refused the call: rate limited",
        ),
        (
            "levels-result-list",
            200,
            "data: {\"result\": [1]}\n".to_owned(),
            "a result that is not an object",
        ),
        (
            "levels-content-strings",
            200,
            event(json!({"content": ["x"]})),
            "a reply that is not JSON",
        ),
        (
            "levels-content-text",
            200,
            event(json!({"content": "x"})),
            "content that is not a list",
        ),
        (
            "levels-data-list",
            200,
            "data: [1, 2]\n".to_owned(),
            "no JSON-RPC reply",
        ),
        (
            "levels-500",
            500,
            "no".to_owned(),
            "levels.fyi answered HTTP 500",
        ),
        (
            "levels-rpc",
            200,
            "data: {\"error\": {\"message\": \"nope\"}}\n".to_owned(),
            "refused the call: nope",
        ),
        (
            "levels-tool",
            200,
            event(
                json!({"isError": true, "content": [{"type": "text", "text": "Sign in to Levels.fyi"}]}),
            ),
            "tool error: Sign in to Levels.fyi",
        ),
        (
            "levels-cut",
            200,
            "data: {\"resu".to_owned(),
            "cut short or is not JSON",
        ),
        (
            "levels-prose",
            200,
            text("not json"),
            "a reply that is not JSON",
        ),
        (
            "levels-silent",
            200,
            "event: ping\n".to_owned(),
            "no JSON-RPC reply",
        ),
    ] {
        let (url, _) = server(status, body);
        let home = home(id, &url, &[PLAIN]);
        let (code, out) = levels(&home, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
        assert_eq!(code, 1, "{id}: {out}");
        assert!(out.contains(why), "{id}: {out}");
        if status == 401 {
            assert!(out.contains("sign in again"), "{out}");
        }
        assert!(!out.contains(TOKEN), "{id}");
        assert_eq!(out.lines().count(), 1, "{id}: {out}");
        assert_eq!(saved(&home), None, "{id}");
    }
}

#[test]
fn a_live_request_times_out_before_a_late_reply_can_be_saved() {
    use std::time::{Duration, Instant};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let h = home("levels-timeout", &url, &[PLAIN]);
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&stream);
        let start = Instant::now();
        stream
            .set_read_timeout(Some(Duration::from_secs(40)))
            .unwrap();
        assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
        start.elapsed()
    });
    let (code, out) = levels(&h, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("did not answer in 30 s"), "{out}");
    let elapsed = server.join().unwrap();
    assert!((29..40).contains(&elapsed.as_secs()), "{elapsed:?}");
    assert_eq!(saved(&h), None);
}

#[test]
fn a_plain_json_reply_reads_like_an_event_stream() {
    let data = bands();
    let plain = data.lines().find_map(|line| line.strip_prefix("data: "));
    let (url, _) = server(200, plain.unwrap().to_owned());
    let home = home("levels-plain", &url, &[PLAIN]);
    let args = ["Example Co", "Empty Co", WITH_TOKEN[0], WITH_TOKEN[1]];
    assert_eq!(levels(&home, &args), (0, SHOWN.to_owned()));
}

#[test]
fn a_reply_of_another_shape_saves_no_band() {
    for (id, reply) in [
        ("levels-shape-list", json!([{"companySlug": "example-co"}])),
        ("levels-shape-text", json!("rate limited")),
        ("levels-shape-no-list", json!({"companies": "example-co"})),
        ("levels-shape-names", json!({"companies": ["example-co"]})),
        (
            "levels-shape-rows",
            json!({"companies": [{"companySlug": "example-co", "levels": ["E5"]}]}),
        ),
        (
            "levels-shape-levels",
            json!({"companies": [{"companySlug": "example-co", "levels": "E5"}]}),
        ),
    ] {
        let text = reply.to_string();
        let body = event(json!({"content": [{"type": "text", "text": text}]}));
        let (url, _) = server(200, body);
        let home = home(id, &url, &[PLAIN]);
        let (code, out) = levels(&home, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
        assert_eq!(code, 0, "{id}: {out}");
        assert!(saved(&home).is_none_or(|bands| bands == json!({})), "{id}");
    }
}

#[test]
fn no_token_and_a_refused_host_send_nothing() {
    let (url, seen) = server(200, bands());
    let open = home("levels-no-token", &url, &[PLAIN]);
    let (code, out) = levels(&open, &["Example Co"]);
    assert_eq!(code, 1);
    assert!(out.contains("careerbrew secret set levels-fyi"), "{out}");
    assert_eq!(saved(&open), None);

    let closed = home(
        "levels-host",
        &url,
        &[
            PLAIN,
            ("plugins.lock.json", r#"{"plugins":{"acme":{}}}"#),
            (
                "plugins/acme/careerbrew-plugin.yaml",
                "name: acme\nversion: '1'\npolicy:\n  allowed_hosts: [example.com]\n",
            ),
        ],
    );
    let (code, out) = levels(&closed, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("host mcp.levels.fyi is not in the plugin policy"),
        "{out}"
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_recorded_reply_answers_without_a_server() {
    let replies = tempfile::tempdir().unwrap();
    let folder = replies.path().join("mcp.levels.fyi");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("get-salaries-by-company-level.sse"), bands()).unwrap();
    let mut home = home("levels-recorded", "http://127.0.0.1:9/", &[PLAIN]);
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        replies.path().to_str().unwrap(),
    );
    let args = ["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]];
    assert_eq!(levels(&home, &args), (0, SHOWN.to_owned()));
}

/// Run `jobs levels`: (exit code, stderr). Nothing may be on stdout.
#[track_caller]
fn silent(home: &Home, args: &[&str]) -> (i32, String) {
    let mut command = Command::new(BIN);
    command.args(["jobs", "levels"]).args(args);
    base(&mut command, home);
    let done = command.output().unwrap();
    let error = String::from_utf8(done.stderr).unwrap();
    assert!(done.stdout.is_empty(), "{error}");
    (done.status.code().unwrap(), error)
}

fn put_bands(home: &Home, text: &str) {
    std::fs::create_dir_all(home.data.join("jobs")).unwrap();
    std::fs::write(home.data.join("jobs/pay-bands.json"), text).unwrap();
}

#[test]
fn a_cut_short_band_file_is_refused_before_the_token() {
    let (url, seen) = server(200, bands());
    let home = home("levels-damaged", &url, &[PLAIN]);
    put_bands(&home, "{");
    // Python reads the token first, so with none that is the answer.
    let (code, out) = levels(&home, &["Example Co"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("sign-in token"), "{out}");
    let (code, said) = silent(&home, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
    assert_eq!(code, 2, "{said}");
    assert_eq!(
        said,
        "error: jobs/pay-bands.json is not valid JSON, so correct it with careerbrew data edit jobs/pay-bands.json; nothing was sent.\n"
    );
    assert!(seen.lock().unwrap().is_empty());
}

/// `cmd_jobs_levels` prints `str()` of what a band holds, and a file that is
/// not a map shows nothing (src/careerbrew/cli.py:131-141).
#[test]
fn a_band_file_of_another_shape_is_shown_as_python_shows_it() {
    let (url, seen) = server(200, bands());
    for (id, text, shown) in [
        (
            "levels-list",
            "[1]",
            "0 companies with levels.fyi pay bands\n",
        ),
        (
            "levels-odd-fields",
            r#"{"b":{"location":7,"family":[1.5,true,null,{"k":"v"}],"levels":0},"a":{"levels":[{"level":null,"name":7,"median":true}]},"c":3}"#,
            "2 companies with levels.fyi pay bands\n\
             a (None, None)\n\
             \x20 None 7: 1 USD a year (median total pay)\n\
             b (7, [1.5, True, None, {'k': 'v'}])\n",
        ),
    ] {
        let home = home(id, &url, &[PLAIN]);
        put_bands(&home, text);
        assert_eq!(levels(&home, &[]), (0, shown.to_owned()), "{text}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

/// Each of these stops Python too.
#[test]
fn a_band_file_no_one_can_use_is_named() {
    let (url, seen) = server(200, bands());
    for (id, text, said) in [
        ("levels-not-json", "{]", "is not valid JSON"),
        (
            "levels-no-median",
            r#"{"a":{"levels":[{"level":"L1"}]}}"#,
            "holds a value that cannot be printed",
        ),
        (
            "levels-text-levels",
            r#"{"a":{"levels":"x"}}"#,
            "cannot be printed",
        ),
    ] {
        let home = home(id, &url, &[PLAIN]);
        put_bands(&home, text);
        let (code, error) = silent(&home, &[]);
        assert_eq!(code, 2, "{error}");
        assert!(error.contains(said), "{text}: {error}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

/// Python fetches, then fails on `bands[key] = ...` (levels.py:172).
#[test]
fn a_reply_is_not_saved_into_a_band_file_that_is_no_map() {
    let (url, seen) = server(200, bands());
    let home = home("levels-save-list", &url, &[PLAIN]);
    put_bands(&home, "[1]");
    let (code, out) = levels(&home, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("does not hold a map of companies"), "{out}");
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert_eq!(saved(&home), Some(serde_json::json!([1])));
}

#[test]
fn a_damaged_cache_of_the_second_batch_stops_the_first_request() {
    let (url, seen) = server(200, bands());
    let home = home("levels-bad-cache", &url, &[PLAIN]);
    let args = ["a", "b", "c", "d", "e", "f", WITH_TOKEN[0], WITH_TOKEN[1]];
    assert_eq!(levels(&home, &args).0, 0);
    let cache = home.data.join("cache");
    let entries: Vec<_> = std::fs::read_dir(&cache)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 2, "no probe file is left behind");
    // Which file is the second batch is not known: damage each in turn.
    for damaged in &entries {
        let good = std::fs::read(damaged).unwrap();
        let name = damaged.file_name().unwrap().to_str().unwrap();
        std::fs::write(damaged, "{").unwrap();
        let (code, said) = silent(&home, &args);
        assert_eq!(code, 2, "{said}");
        assert_eq!(
            said,
            format!("error: A saved levels.fyi reply is not valid JSON, so delete the file named below or add --no-cache; nothing was sent.\nfile: cache/{name}\n")
        );
        // `entry["at"]` and a fresh `entry["value"]` stop Python (store.py:278).
        for text in [
            r#"{"value": 1}"#,
            r#"{"at": "soon", "value": 1}"#,
            r#"{"at": 9e18}"#,
            "[1]",
        ] {
            std::fs::write(damaged, text).unwrap();
            let (code, said) = silent(&home, &args);
            assert_eq!(code, 2, "{text}: {said}");
            assert!(said.contains("has no usable time or value"), "{said}");
            assert!(said.contains(name), "{said}");
        }
        std::fs::write(damaged, good).unwrap();
    }
    assert_eq!(seen.lock().unwrap().len(), 2);
}

/// `urllib` ignores `ALL_PROXY`, so the request goes direct (#2274).
#[test]
fn a_socks_proxy_for_all_addresses_is_ignored_as_urllib_does() {
    let (url, seen) = server(200, bands());
    let mut home = home("levels-proxy", &url, &[PLAIN]);
    with_env(&mut home, "ALL_PROXY", "socks5://127.0.0.1:9");
    let (code, out) = levels(&home, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
    assert_eq!(code, 0, "{out}");
    assert!(!seen.lock().unwrap().is_empty());
}

/// `store.cached` answers a saved batch with no request, so Python never
/// looks at the proxy (src/careerbrew/jobs/levels.py).
#[test]
fn a_cached_answer_ignores_a_proxy_nothing_can_use() {
    let (url, seen) = server(200, bands());
    let mut home = home("levels-cached-proxy", &url, &[PLAIN]);
    let args = ["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]];
    let first = levels(&home, &args);
    assert_eq!(first.0, 0, "{}", first.1);
    with_env(&mut home, "HTTPS_PROXY", "http://proxy.example.com:port");
    assert_eq!(levels(&home, &args), first);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_proxy_address_nothing_can_use_is_named() {
    let (url, seen) = server(200, bands());
    let mut home = home("levels-bad-proxy", &url, &[PLAIN]);
    with_env(&mut home, "HTTPS_PROXY", "http://proxy.example.com:port");
    let mut command = Command::new(BIN);
    command
        .args(["jobs", "levels", "Example Co"])
        .args(WITH_TOKEN);
    base(&mut command, &home);
    let done = command.output().unwrap();
    let said = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(2), "{said}");
    assert!(said.contains("the proxy in HTTPS_PROXY"), "{said}");
    assert!(seen.lock().unwrap().is_empty());
}

/// `paths.sub` cannot make the folder, so Python stops too.
#[test]
fn a_file_in_a_folders_place_is_named_before_any_request() {
    let (url, seen) = server(200, bands());
    for (folder, id) in [("jobs", "levels-no-jobs"), ("cache", "levels-no-cache")] {
        let home = home(id, &url, &[PLAIN]);
        std::fs::write(home.data.join(folder), "").unwrap();
        let (code, said) = silent(&home, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
        assert_eq!(code, 2, "{said}");
        assert!(said.contains(&format!("file: {folder}\n")), "{said}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

/// `int()` reads these port spellings, so the run is not refused. The test
/// server is `http`, so this proxy is not used; `transport.rs` checks the
/// parsed port.
#[test]
fn a_proxy_port_int_reads_is_not_refused() {
    let (url, seen) = server(200, bands());
    let mut home = home("levels-port", &url, &[PLAIN]);
    // Nothing listens on port 9.
    with_env(&mut home, "HTTPS_PROXY", "http://127.0.0.1: +0_9 ");
    let (code, out) = levels(&home, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
    assert_ne!(code, 2, "{out}");
    assert!(!out.contains("cannot use the proxy"), "{out}");
    assert!(seen.lock().unwrap().len() <= 1);
}

#[test]
fn a_redirect_and_a_refused_connection_are_named_as_python_names_them() {
    let (other, seen) = server(200, bands());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            read_request(&stream);
            write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {other}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
        }
    });
    let moved = home("levels-moved", &url, &[PLAIN]);
    let (code, out) = levels(&moved, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("redirect to another address refused for a request that carries a token"),
        "{out}"
    );
    assert!(seen.lock().unwrap().is_empty());

    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", closed.local_addr().unwrap());
    drop(closed);
    let home = home("levels-refused", &url, &[PLAIN]);
    let (code, out) = levels(&home, &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("levels.fyi is unreachable (ConnectionRefusedError)"),
        "{out}"
    );
}

#[test]
fn a_band_file_that_cannot_be_read_is_named() {
    let (url, seen) = server(200, bands());
    let home = home("levels-unreadable", &url, &[PLAIN]);
    // A folder where the file goes cannot be read, also by root.
    std::fs::create_dir_all(home.data.join("jobs/pay-bands.json")).unwrap();
    for args in [&[][..], &["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]]] {
        let (code, said) = silent(&home, args);
        assert_eq!(code, 2, "{said}");
        assert!(said.contains("cannot read a saved pay band"), "{said}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

/// `bool` is an `int` to `time.time() - entry["at"]`: True is long ago.
#[test]
fn a_clock_correction_invalidates_a_future_reply() {
    // Intentional difference from Python (#3212). Keep a usable reply but
    // move its timestamp two days ahead after the clock correction.
    let (url, seen) = server(200, bands());
    let home = home("levels-future", &url, &[PLAIN]);
    let args = ["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]];
    let first = levels(&home, &args);
    assert_eq!(first.0, 0);
    for entry in std::fs::read_dir(home.data.join("cache")).unwrap() {
        let path = entry.unwrap().path();
        let mut reply: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        reply["at"] = json!(reply["at"].as_f64().unwrap() + 2.0 * 86400.0);
        std::fs::write(path, reply.to_string()).unwrap();
    }
    assert_eq!(levels(&home, &args), first);
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert_eq!(levels(&home, &args), first);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[test]
fn a_cache_entry_with_a_boolean_time_is_fetched_again() {
    let (url, seen) = server(200, bands());
    let home = home("levels-bool-at", &url, &[PLAIN]);
    let args = ["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]];
    let first = levels(&home, &args);
    assert_eq!(first.0, 0, "{}", first.1);
    for entry in std::fs::read_dir(home.data.join("cache")).unwrap() {
        std::fs::write(entry.unwrap().path(), r#"{"at": true, "value": {}}"#).unwrap();
    }
    assert_eq!(levels(&home, &args), first);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[test]
fn a_jobs_folder_that_cannot_be_made_is_named_with_no_company() {
    let (url, seen) = server(200, bands());
    let dangling = home("levels-dangling", &url, &[PLAIN]);
    std::os::unix::fs::symlink("/nonexistent", dangling.data.join("jobs")).unwrap();
    let file = home("levels-jobs-file", &url, &[PLAIN]);
    std::fs::write(file.data.join("jobs"), "").unwrap();
    for home in [&dangling, &file] {
        let (code, said) = silent(home, &[]);
        assert_eq!(code, 2, "{said}");
        assert!(said.contains("cannot make the jobs folder"), "{said}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn deeply_nested_files_stop_before_the_first_request() {
    let (url, seen) = server(200, bands());
    let home = home("levels-depth", &url, &[PLAIN]);
    let deep = format!("{}0{}", "[".repeat(200), "]".repeat(200));
    let args = ["Example Co", WITH_TOKEN[0], WITH_TOKEN[1]];
    put_bands(&home, &deep);
    let check = |rel: &str| {
        common::assert_damage(&home,&["jobs","levels",args[0],args[1],args[2]],&format!("error: {rel}, item 1, key root: JSON nesting is too deep (fix: restore it from a backup). Nothing was changed."))
    };
    check("jobs/pay-bands.json");
    assert!(seen.lock().unwrap().is_empty());
    put_bands(&home, "{}");
    assert_eq!(levels(&home, &args).0, 0);
    let cache = std::fs::read_dir(home.data.join("cache"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let saved = std::fs::read(&cache).unwrap();
    std::fs::write(&cache, deep).unwrap();
    check(cache.strip_prefix(&home.data).unwrap().to_str().unwrap());
    std::fs::write(cache, saved).unwrap();
    assert_eq!(levels(&home, &args).0, 0);
    assert_eq!(seen.lock().unwrap().len(), 1);
}
