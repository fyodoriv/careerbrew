//! One bad source never stops the others (#3060): made-up servers on the
//! loopback address, synthetic homes, no real service.
mod port_home;
use port_home::Home;

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

const NOW: &str = "2026-10-20T09:00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const TOKEN: (&str, &str) = ("SYNTH_TOKEN", "synthetic-token-value");

type Asked = Arc<Mutex<Vec<String>>>;

/// A loopback server that keeps each request line and answers with the raw
/// HTTP text `answer` gives for it.
fn serve(answer: impl Fn(&str, &str) -> String + Send + 'static) -> (String, Asked) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    let asked = Asked::default();
    let seen = Arc::clone(&asked);
    let own = address.clone();
    std::thread::spawn(move || {
        for link in server.incoming() {
            let mut link = link.unwrap();
            let first = request_line(&link);
            seen.lock().unwrap().push(first.clone());
            let _ = link.write_all(answer(&first, &own).as_bytes());
        }
    });
    (address, asked)
}

fn request_line(link: &TcpStream) -> String {
    let mut lines = BufReader::new(link.try_clone().unwrap()).lines();
    let first = lines.next().unwrap().unwrap();
    while !lines.next().unwrap().unwrap().is_empty() {}
    first
}

fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn redirect(location: &str) -> String {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

/// `count` pull requests of one search page, with ids from `first`.
fn pulls(first: usize, count: usize, total: usize) -> String {
    let items: Vec<String> = (first..first + count)
        .map(|n| {
            format!(
                r#"{{"id":{n},"title":"synthetic change {n}","created_at":"2026-10-01T10:00:00Z"}}"#
            )
        })
        .collect();
    format!(r#"{{"total_count":{total},"items":[{}]}}"#, items.join(","))
}

fn page_of(line: &str) -> usize {
    line.split_once("&page=")
        .and_then(|(_, rest)| rest.split([' ', '&']).next()?.parse().ok())
        .unwrap_or(1)
}

fn github_source(api: &str) -> String {
    format!("- {{kind: github, api: '{api}', user: synth, token: 'env:SYNTH_TOKEN'}}\n")
}

fn sources(home: &Home, apis: &[&str]) {
    let rows: String = apis.iter().map(|api| github_source(api)).collect();
    home.write("work/sources.yaml", &format!("sources:\n{rows}"));
}

/// A server with `count` pull requests and no review.
fn healthy() -> (String, Asked) {
    serve(|line, _| {
        if line.contains("reviewed-by") {
            ok(r#"{"items":[]}"#)
        } else {
            ok(&pulls(1, 1, 1))
        }
    })
}

/// An address nothing listens on.
fn closed_port() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", server.local_addr().unwrap())
}

#[test]
fn each_bad_source_gets_one_error_line_and_the_good_one_is_saved() {
    let (good, _) = healthy();
    // It takes the connection and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let silent_api = format!("http://{}", silent.local_addr().unwrap());
    let (cut, _) = serve(|_, _| {
        "HTTP/1.1 200 OK\r\nContent-Length: 500\r\nConnection: close\r\n\r\n{\"items\":[".to_owned()
    });
    // Its own origin, with no end: followed five times, then refused.
    let (same_host, followed) = serve(|_, own| redirect(&format!("{own}/again")));
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let target = format!("http://{}/", elsewhere.local_addr().unwrap());
    let (other_host, _) = serve(move |_, _| redirect(&target));
    let closed = closed_port();
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(
        &home,
        &[
            &closed,
            "https://no-such-host.invalid",
            &silent_api,
            &cut,
            &same_host,
            &other_host,
            &good,
        ],
    );

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);

    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.contains("evidence: 1 new, 1 total, 6 source error(s)"),
        "{out}{err}"
    );
    let lines: Vec<&str> = out
        .lines()
        .filter_map(|line| line.trim().strip_prefix("source error github: "))
        .collect();
    assert_eq!(
        lines,
        [
            "<urlopen error could not connect>",
            "<urlopen error the host name did not resolve>",
            "<urlopen error timed out>",
            "<urlopen error the answer was cut off>",
            "<urlopen error a redirect was not followed (HTTP 302)>",
            "<urlopen error a redirect was not followed (HTTP 302)>",
        ],
        "{out}"
    );
    assert!(!format!("{out}{err}").contains(TOKEN.1), "{out}{err}");
    assert!(home
        .read("work/evidence.jsonl")
        .contains("synthetic change 1"));
    assert_eq!(followed.lock().unwrap().len(), 6);
    assert_eq!(
        elsewhere.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "a request reached the redirect target"
    );
}

#[test]
fn checkup_saves_the_good_source_beside_an_unreachable_one() {
    let (good, _) = healthy();
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(&home, &[&closed_port(), &good]);

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["checkup"]);

    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("1 source error(s)"), "{out}{err}");
    assert!(home
        .read("work/evidence.jsonl")
        .contains("synthetic change 1"));
}

#[test]
fn github_reads_every_page_of_pull_requests_and_reviews() {
    let (api, asked) = serve(|line, own| {
        let mine = r#"{"user":{"login":"synth"},"state":"APPROVED","submitted_at":"2026-10-20T08:00:00Z"}"#;
        let other = r#"{"user":{"login":"other"},"submitted_at":"2026-10-20T08:00:00Z"}"#;
        // Intentional difference from Python (#3137): review 1,001 counts.
        if line.contains("/pulls/7/reviews") && page_of(line) <= 10 {
            ok(&format!("[{}]", vec![other; 100].join(",")))
        } else if line.contains("/reviews") {
            ok(&format!("[{mine}]"))
        } else if line.contains("reviewed-by") {
            let numbers = if page_of(line) == 1 { 1..=50 } else { 51..=51 };
            let rows: Vec<String> = numbers
                .map(|n| format!(r#"{{"repository_url":"{own}/repos/synth/app","number":{n}}}"#))
                .collect();
            ok(&format!(r#"{{"items":[{}]}}"#, rows.join(",")))
        } else {
            match page_of(line) {
                1 => ok(&pulls(1, 100, 205)),
                2 => ok(&pulls(101, 100, 205)),
                _ => ok(&pulls(201, 5, 205)),
            }
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(&home, &[&api]);

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);

    assert_eq!(code, 0, "{out}{err}");
    // 205 pull requests and the one row of the reviews.
    assert!(out.contains("evidence: 206 new"), "{out}{err}");
    assert!(
        home.read("work/evidence.jsonl")
            .contains("Reviewed 51 pull requests"),
        "{out}"
    );
    assert!(!out.contains("was cut"), "{out}");
    let asked = asked.lock().unwrap();
    let searches = asked
        .iter()
        .filter(|line| line.contains("author%3A"))
        .count();
    assert_eq!(searches, 3, "{asked:?}");
}

#[test]
fn github_says_when_the_search_limit_cuts_the_list() {
    let (api, asked) = serve(|line, _| {
        if line.contains("reviewed-by") {
            ok(r#"{"items":[]}"#)
        } else {
            ok(&pulls((page_of(line) - 1) * 100 + 1, 100, 1500))
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(&home, &[&api]);

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);

    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("evidence: 1000 new"), "{out}{err}");
    assert!(
        out.contains("note: github: the list of pull requests was cut at 1000"),
        "{out}"
    );
    let asked = asked.lock().unwrap();
    assert!(asked.iter().all(|line| page_of(line) <= 10), "{asked:?}");
}

#[test]
fn outlook_follows_the_next_page_on_the_same_host_only() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let away = format!("http://{}/me/calendarView", elsewhere.local_addr().unwrap());
    let (api, asked) = serve(move |line, own| {
        let (id, next) = if line.contains("skip") {
            ("second", away.clone())
        } else {
            ("first", format!("{own}/me/calendarView?$skip=500"))
        };
        ok(&format!(
            r#"{{"value":[{{"id":"{id}","subject":"synthetic {id} sync","isOrganizer":true,"start":{{"dateTime":"2026-10-01T10:00:00"}}}}],"@odata.nextLink":"{next}"}}"#
        ))
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    home.write(
        "work/sources.yaml",
        &format!("sources:\n- {{kind: outlook, api: '{api}', token: 'env:SYNTH_TOKEN'}}\n"),
    );

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);

    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("evidence: 2 new"), "{out}{err}");
    assert!(
        out.contains("note: outlook: the list of calendar entries was cut"),
        "{out}"
    );
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(
        elsewhere.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "the token went to another host"
    );
}

fn unavailable() -> String {
    "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
}

const CUT_BY_503: &str = "is not complete: HTTP Error 503: Service Unavailable";

#[test]
fn pagerduty_keeps_a_hundred_acknowledgements_before_a_503() {
    // Intentional difference from Python (#3137): preserve page one.
    let (api, _) = serve(|line, _| {
        if line.contains("/users/me") {
            return ok(r#"{"user":{"id":"U1"}}"#);
        }
        if !line.contains("offset=0") {
            return unavailable();
        }
        let entries: Vec<_> = (0..100)
            .map(|id| {
                serde_json::json!({
                    "id":format!("ack-{id}"), "type":"acknowledge_log_entry",
                    "agent":{"id":"U1"}, "created_at":"2026-10-20T08:00:00Z",
                    "incident":{"summary":format!("Synthetic incident {id}")}
                })
            })
            .collect();
        ok(&serde_json::json!({"log_entries":entries,"more":true}).to_string())
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    home.write(
        "work/sources.yaml",
        &format!("sources:\n- {{kind: pagerduty, api: '{api}', token: 'env:SYNTH_TOKEN'}}\n"),
    );
    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("evidence: 100 new"), "{out}{err}");
    assert!(
        out.contains(&format!(
            "note: pagerduty: the list of log entries {CUT_BY_503}"
        )),
        "{out}"
    );
    assert_eq!(home.read("work/evidence.jsonl").lines().count(), 100);
}

#[test]
fn github_keeps_the_pages_read_before_a_failed_one() {
    let (api, _) = serve(|line, own| {
        if page_of(line) > 1 {
            unavailable()
        } else if line.contains("/reviews") {
            let other = r#"{"user":{"login":"other"}}"#;
            ok(&format!("[{}]", vec![other; 100].join(",")))
        } else if line.contains("reviewed-by") {
            ok(&format!(
                r#"{{"items":[{{"repository_url":"{own}/repos/synth/app","number":7}}]}}"#
            ))
        } else {
            ok(&pulls(1, 100, 205))
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(&home, &[&api]);

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);

    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("evidence: 100 new"), "{out}{err}");
    for list in ["pull requests", "reviews"] {
        let note = format!("note: github: the list of {list} {CUT_BY_503}");
        assert!(out.contains(&note), "{out}");
    }
}

#[test]
fn outlook_keeps_the_entries_read_before_a_failed_page() {
    let (api, _) = serve(|line, own| {
        if line.contains("skip") {
            return unavailable();
        }
        ok(&format!(
            r#"{{"value":[{{"id":"first","subject":"synthetic sync","isOrganizer":true,"start":{{"dateTime":"2026-10-01T10:00:00"}}}}],"@odata.nextLink":"{own}/me/calendarView?$skip=500"}}"#
        ))
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    home.write(
        "work/sources.yaml",
        &format!("sources:\n- {{kind: outlook, api: '{api}', token: 'env:SYNTH_TOKEN'}}\n"),
    );

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);

    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("evidence: 1 new"), "{out}{err}");
    let note = format!("note: outlook: the list of calendar entries {CUT_BY_503}");
    assert!(out.contains(&note), "{out}");
}

#[test]
fn a_redirect_on_the_same_origin_is_followed() {
    let (api, _) = serve(|line, _| {
        let target = line.split(' ').nth(1).unwrap();
        if !target.starts_with("/moved") {
            redirect(&format!("/moved{target}"))
        } else if line.contains("reviewed-by") {
            ok(r#"{"items":[]}"#)
        } else {
            ok(&pulls(1, 1, 1))
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(&home, &[&api]);

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);

    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("evidence: 1 new"), "{out}{err}");
}

#[test]
fn a_project_name_outside_ascii_does_not_stop_the_proof_list() {
    let row = |id: &str, project: &str| {
        format!(
            r#"{{"id":"{id}","claim":"synthetic claim","project":"{project}","status":"shipped","role":"led","start":"2026-09-01","end":"2026-09-02","verdict":"pass","round":1,"sources":[],"metric":"","metric_scope":"","co_owners":[],"history":[]}}"#
        )
    };
    let rows = format!("{}\n{}\n", row("p1", "Ünïcode Проект"), row("p2", "Alpha"));
    let home = Home::new(&[SETTINGS, PLAIN, ("work/proofs/records.jsonl", &rows)]);

    for args in [
        &["work", "proofs", "list", "--json"][..],
        &["work", "proofs", "view", "promo", "--json"],
        &["work", "proofs", "view", "monthly", "--json"],
        &["work", "proofs", "view", "linkedin", "--json"],
    ] {
        let out = home.ok(NOW, args);
        assert!(out.contains("\"p1\""), "{args:?}: {out}");
    }
    let out = home.ok(
        NOW,
        &[
            "work",
            "proofs",
            "list",
            "--project",
            "ÜNÏCODE проект",
            "--json",
        ],
    );
    assert!(out.contains("\"p1\"") && !out.contains("\"p2\""), "{out}");
}
