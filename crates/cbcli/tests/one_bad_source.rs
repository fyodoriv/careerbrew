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

    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("source github: failed"), "{out}");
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

    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("source outlook: failed"), "{out}");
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
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("source pagerduty: failed"), "{out}");
    assert!(out.contains("evidence: 100 new"), "{out}{err}");
    assert!(
        out.contains(&format!(
            "note: pagerduty: the list of log entries {CUT_BY_503}"
        )),
        "{out}"
    );
    assert_eq!(home.read("work/evidence.jsonl").lines().count(), 100);
}

/// Intentional difference from Python (#3206): a partial count cannot replace a complete one.
#[test]
fn github_keeps_the_complete_daily_review_count() {
    let second = std::sync::atomic::AtomicBool::new(false);
    let (api, _) = serve(move |line, own| {
        if line.contains("reviewed-by") {
            ok(&format!(
                r#"{{"items":[{{"repository_url":"{own}/repos/synth/app","number":1}},{{"repository_url":"{own}/repos/synth/app","number":2}}]}}"#
            ))
        } else if line.contains("/pulls/2/reviews") && page_of(line) == 1 {
            ok(&format!(
                "[{}]",
                vec![r#"{"user":{"login":"other"}}"#; 100].join(",")
            ))
        } else if line.contains("/pulls/2/reviews")
            && second.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            unavailable()
        } else if line.contains("/reviews") {
            ok(r#"[{"user":{"login":"synth"},"submitted_at":"2026-10-20T08:00:00Z"}]"#)
        } else {
            ok(r#"{"items":[]}"#)
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(&home, &[&api]);
    for failed in [false, true] {
        let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);
        assert_eq!(code, i32::from(failed), "{out}{err}");
        assert_eq!(
            out.contains(&format!("github: the list of reviews {CUT_BY_503}")),
            failed,
            "{out}"
        );
        let saved = home.read("work/evidence.jsonl");
        assert!(saved.contains("Reviewed 2 pull requests"), "{saved}");
        assert!(!saved.contains("Reviewed 1 pull requests"));
    }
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
    home.write("work/collect-counts.json", r#"{"github":205}"#);

    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);

    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("source github: failed"), "{out}");
    assert!(out.contains("evidence: 100 new"), "{out}{err}");
    assert!(!out.contains("source github: 100 new"), "{out}");
    assert_eq!(
        home.read("work/collect-counts.json").trim(),
        r#"{"github":205}"#
    );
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

    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("source outlook: failed"), "{out}");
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

// A full first page is not the whole answer (#3147).

const PAGED_AT: &str = "2026-10-19T10:00:00Z";

fn feed(home: &Home, kind: &str, api: &str) {
    home.write(
        "work/sources.yaml",
        &format!("sources:\n- {{kind: {kind}, api: '{api}', token: 'env:SYNTH_TOKEN'}}\n"),
    );
}

fn pulled(kind: &str, api: &str) -> String {
    let home = Home::new(&[SETTINGS, PLAIN]);
    feed(&home, kind, api);
    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "feed", "pull"]);
    assert_eq!(code, 0, "{out}{err}");
    out
}

/// One Outlook row that works as a calendar entry and as a message.
fn outlook_page(id: &str, next: &str) -> String {
    let next = if next.is_empty() {
        String::new()
    } else {
        format!(r#","@odata.nextLink":"{next}""#)
    };
    ok(&format!(
        r#"{{"value":[{{"id":"{id}","subject":"synthetic {id}","receivedDateTime":"{PAGED_AT}","start":{{"dateTime":"2026-10-19T10:00:00"}}}}]{next}}}"#
    ))
}

#[test]
fn the_feed_reads_every_outlook_page() {
    let (api, _) = serve(|line, own| {
        let list = if line.contains("calendarView") {
            "calendarView"
        } else {
            "messages"
        };
        if line.contains("/me ") {
            ok(r#"{"mail":"synth@example.test"}"#)
        } else if line.contains("skip") {
            outlook_page(&format!("second-{list}"), "")
        } else {
            let next = format!("{own}/me/{list}?$skip=1");
            outlook_page(&format!("first-{list}"), &next)
        }
    });

    let out = pulled("outlook", &api);

    assert!(out.contains("4 new, 0 updated, 0 error(s)"), "{out}");
    assert!(!out.contains("note:"), "{out}");
}

#[test]
fn a_feed_list_that_does_not_end_is_cut_and_named() {
    let (api, asked) = serve(|line, own| {
        if line.contains("/me ") {
            ok(r#"{"mail":"synth@example.test"}"#)
        } else if line.contains("calendarView") {
            // Another host: the token stays here.
            outlook_page("meeting", "http://elsewhere.invalid/me/calendarView")
        } else {
            outlook_page("mail", &format!("{own}/me/messages?$skip=1"))
        }
    });

    let out = pulled("outlook", &api);

    for list in ["calendar entries", "mail"] {
        let note = format!("note: outlook: the list of {list} was cut");
        assert!(out.contains(&note), "{out}");
    }
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 12, "{asked:?}");
}

#[test]
fn the_feed_keeps_the_mail_read_before_a_failed_page() {
    let (api, _) = serve(|line, own| {
        if line.contains("/me ") {
            ok(r#"{"mail":"synth@example.test"}"#)
        } else if line.contains("calendarView") {
            ok(r#"{"value":[]}"#)
        } else if line.contains("skip") {
            unavailable()
        } else {
            outlook_page("mail", &format!("{own}/me/messages?$skip=1"))
        }
    });

    let out = pulled("outlook", &api);

    assert!(out.contains("1 new, 0 updated, 0 error(s)"), "{out}");
    let note = format!("note: outlook: the list of mail {CUT_BY_503}");
    assert!(out.contains(&note), "{out}");
}

#[test]
fn the_feed_reads_every_pagerduty_incident() {
    let (api, _) = serve(|line, _| {
        if line.contains("/users/me") {
            ok(r#"{"user":{"id":"U1"}}"#)
        } else if line.contains("/log_entries") {
            ok(r#"{"log_entries":[],"more":false}"#)
        } else {
            let (id, more) = if line.contains("offset=1") {
                ("P2", false)
            } else {
                ("P1", true)
            };
            ok(&format!(
                r#"{{"incidents":[{{"id":"{id}","title":"synthetic page","status":"triggered","created_at":"{PAGED_AT}"}}],"more":{more}}}"#
            ))
        }
    });

    let out = pulled("pagerduty", &api);

    assert!(out.contains("2 new, 0 updated, 0 error(s)"), "{out}");
}

// Intentional difference from Python (#3333). A missing assignment needs
// confirmation by ID, even inside the list's time window.
fn pull_pages(home: &Home, now: &str) -> String {
    let (code, out, err) = home.run_with(now, &[TOKEN], &["work", "feed", "pull"]);
    assert_eq!(code, 0, "{out}{err}");
    out
}

#[test]
fn missing_page_closes_only_when_pagerduty_confirms_resolution() {
    use serde_json::{json, Value};
    let first = std::sync::atomic::AtomicBool::new(true);
    let (api, asked) = serve(move |line, _| {
        let incident = |id: &str, status: &str| {
            json!({
                "id": id, "title": id, "created_at": PAGED_AT, "status": status
            })
        };
        match line.split_whitespace().nth(1).unwrap() {
            "/users/me" => ok(r#"{"user":{"id":"U1"}}"#),
            path if path.starts_with("/users/U1/log_entries?") => ok(r#"{"log_entries":[]}"#),
            path if path.starts_with("/incidents?") => {
                let pages = if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    vec![
                        incident("P1", "triggered"),
                        incident("P2", "triggered"),
                        incident("P3", "triggered"),
                    ]
                } else {
                    vec![]
                };
                ok(&json!({"incidents": pages}).to_string())
            }
            "/incidents/P1" => ok(&json!({"incident":incident("P1","resolved")}).to_string()),
            "/incidents/P2" => ok(&json!({"incident":incident("P2","triggered")}).to_string()),
            "/incidents/P3" => NOT_FOUND.into(),
            _ => panic!("{line}"),
        }
    });
    let home = Home::new(&[
        PLAIN,
        (
            "settings.yaml",
            "timezone: Etc/UTC\nrun_pages: false\nnotify_events: true\n",
        ),
    ]);
    feed(&home, "pagerduty", &api);
    pull_pages(&home, NOW);
    assert_eq!(asked.lock().unwrap().len(), 3);
    let (code, out, err) = home.run_with(
        NOW,
        &[("CAREERBREW_NOTIFY", "off")],
        &["notify", "check", "--wait"],
    );
    assert_eq!(code, 0, "{out}{err}");
    let get = |path| {
        let (code, body) = home.get(NOW, path).unwrap();
        assert_eq!(code, 200, "{body}");
        body
    };
    assert_eq!(get("/api/feed/asks")["total"], 3);
    assert_eq!(
        get("/api/notifications")["items"].as_array().unwrap().len(),
        3
    );
    let events = "work/feed/events.jsonl";
    let mut reviewed = String::new();
    for line in home.read(events).lines() {
        let mut row: Value = serde_json::from_str(line).unwrap();
        if row["id"] == "pagerduty:P1" {
            row["agent_analysis"] =
                json!({"needs_user":true, "summary":"Check page", "project":""});
        }
        reviewed.push_str(&format!("{row}\n"));
    }
    home.write(events, &reviewed);
    let out = pull_pages(&home, "2026-10-23T09:00:00");
    let rows = home
        .read("work/feed/events.jsonl")
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert_eq!(
            row["status"],
            if row["id"] == "pagerduty:P1" {
                "resolved"
            } else {
                "triggered"
            }
        );
    }
    assert_eq!(asked.lock().unwrap().len(), 9);
    let today = get("/api/feed/asks");
    assert_eq!(today["total"], 2);
    assert!(today["asks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["id"] != "pagerduty:P1"));
    let notices = get("/api/notifications");
    assert_eq!(notices["status"]["open"], 2);
    assert_eq!(notices["status"]["unread"], 2);
    let page = notices["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["title"] == "Page: P1")
        .unwrap();
    assert_eq!(page["status"], "done");
    assert_eq!(page["headline"], "PagerDuty: Resolved");
    assert_eq!(page["actions"], json!([]));
    let (code, listed, err) = home.run(NOW, &["notify", "list", "--all"]);
    assert_eq!(code, 0, "{listed}{err}");
    assert!(
        listed.contains("2 open (2 unread)") && listed.contains("PagerDuty: Resolved"),
        "{listed}"
    );
    let (code, out_mark, err) = home.run(NOW, &["work", "feed", "mark", "pagerduty:P2", "done"]);
    assert_eq!(code, 0, "{out_mark}{err}");
    assert_eq!(get("/api/feed/asks")["total"], 1);
    let notices = get("/api/notifications");
    assert_eq!(notices["status"]["open"], 2);
    assert_eq!(notices["status"]["unread"], 2);
    let (code, listed, err) = home.run(NOW, &["notify", "list"]);
    assert_eq!(code, 0, "{listed}{err}");
    assert!(listed.contains("2 open (2 unread)"), "{listed}");
    assert_eq!(out.matches("note:").count(), 1, "{out}");
    assert!(out.contains("HTTP 404"), "{out}");
}

const NOT_FOUND: &str = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

#[test]
fn pagerduty_checks_the_second_account_only_after_reading_both_lists() {
    let (first, a) = serve(|line, _| {
        if line.contains("/users/me") {
            ok(r#"{"user":{"id":"U1"}}"#)
        } else if line.contains("/log_entries") {
            ok(r#"{"log_entries":[]}"#)
        } else if line.contains("/incidents?") {
            ok(r#"{"incidents":[]}"#)
        } else {
            NOT_FOUND.into()
        }
    });
    let initial = std::sync::atomic::AtomicBool::new(true);
    let (second, b) = serve(move |line, _| {
        if line.contains("/users/me") {
            ok(r#"{"user":{"id":"U2"}}"#)
        } else if line.contains("/log_entries") {
            ok(r#"{"log_entries":[]}"#)
        } else if line.contains("/incidents?") {
            let mut pages =
                vec![serde_json::json!({"id":"P2","status":"triggered","created_at":PAGED_AT})];
            if initial.swap(false, std::sync::atomic::Ordering::Relaxed) {
                pages.push(
                    serde_json::json!({"id":"P1","status":"triggered","created_at":PAGED_AT}),
                );
            }
            ok(&serde_json::json!({"incidents":pages}).to_string())
        } else {
            ok(
                r#"{"incident":{"id":"P1","status":"resolved","created_at":"2026-10-19T10:00:00Z"}}"#,
            )
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    feed(&home, "pagerduty", &first);
    home.write(
        "work/connectors.yaml",
        &format!("connectors:\n- {{kind: pagerduty, api: '{second}', token: 'env:SYNTH_TOKEN'}}\n"),
    );
    pull_pages(&home, NOW);
    let out = pull_pages(&home, NOW);
    let rows = home.read("work/feed/events.jsonl");
    assert_eq!(rows.matches("resolved").count(), 1, "{out}");
    assert_eq!(rows.matches("triggered").count(), 1);
    assert!(!out.contains("note:"), "{out}");
    for requests in [a, b] {
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 7);
        assert!(requests[6].contains("/incidents/P1 "));
    }
}

#[test]
fn three_missing_pages_give_one_safe_note() {
    let initial = std::sync::atomic::AtomicBool::new(true);
    let (api, _) = serve(move |line, _| {
        if line.contains("/users/me") {
            ok(r#"{"user":{"id":"U1"}}"#)
        } else if line.contains("/log_entries") {
            ok(r#"{"log_entries":[]}"#)
        } else if line.contains("/incidents?") {
            let count = if initial.swap(false, std::sync::atomic::Ordering::Relaxed) {
                3
            } else {
                0
            };
            let pages = (0..count).map(|i|serde_json::json!({"id":format!("P{i}"),"title":"synthetic-canary","status":"triggered","created_at":PAGED_AT})).collect::<Vec<_>>();
            ok(&serde_json::json!({"incidents":pages}).to_string())
        } else {
            NOT_FOUND.into()
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    feed(&home, "pagerduty", &api);
    pull_pages(&home, NOW);
    let out = pull_pages(&home, NOW);
    assert_eq!(out.matches("note:").count(), 1, "{out}");
    assert!(
        out.contains("3 pages could not be checked (HTTP 404)"),
        "{out}"
    );
    assert!(out.contains("careerbrew work feed mark <id> done"), "{out}");
    // Intentional difference from Python: the owner can look up just these IDs.
    assert!(out.contains("careerbrew data show work/feed/unchecked.json"));
    let (code, ids) = home.tty(NOW, &[], &["data", "show", "work/feed/unchecked.json"]);
    assert_eq!(code, 0);
    for id in ["pagerduty:P0", "pagerduty:P1", "pagerduty:P2"] {
        assert!(ids.contains(id));
        assert!(!out.contains(id));
    }
    assert!(!ids.contains("synthetic-canary") && !ids.contains(TOKEN.1));
    assert!(!out.contains("synthetic-canary") && !out.contains(TOKEN.1));
}

#[test]
fn pagerduty_checks_only_the_twenty_newest_open_pages_once_per_pull() {
    use serde_json::json;
    let first = std::sync::atomic::AtomicBool::new(true);
    let (api, asked) = serve(move |line, _| {
        if line.contains("/users/me") {
            ok(r#"{"user":{"id":"U1"}}"#)
        } else if line.contains("/log_entries") {
            ok(r#"{"log_entries":[]}"#)
        } else if line.contains("/incidents?") {
            let count = if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                21
            } else {
                0
            };
            let pages = (0..count)
                .map(|i| {
                    json!({
                        "id": format!("P{:02}", 21-i), "status": "acknowledged",
                        "created_at": format!("2026-10-20T08:{i:02}:00Z")
                    })
                })
                .collect::<Vec<_>>();
            ok(&json!({"incidents":pages}).to_string())
        } else if line.contains("/incidents/P01 ") {
            redirect("/incidents/P02")
        } else {
            ok(
                r#"{"incident":{"id":"WRONG","status":"resolved","created_at":"2026-10-20T08:00:00Z"}}"#,
            )
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    feed(&home, "pagerduty", &api);
    pull_pages(&home, NOW);
    let config = home.read("work/sources.yaml");
    home.write(
        "work/sources.yaml",
        &format!("{config}{}", config.lines().nth(1).unwrap()),
    );
    let out = pull_pages(&home, NOW);
    let requests = asked.lock().unwrap();
    let details = requests
        .iter()
        .filter(|r| r.contains("/incidents/"))
        .collect::<Vec<_>>();
    assert_eq!(details.len(), 20, "{out}");
    assert_eq!(out.matches("note:").count(), 1, "{out}");
    assert!(
        out.contains("21 pages could not be checked")
            && out.contains("20-request limit")
            && out.contains("answer not understood")
            && out.contains("HTTP 302"),
        "{out}"
    );
    for i in 1..=20 {
        assert!(details
            .iter()
            .any(|r| r.contains(&format!("/incidents/P{i:02} "))));
    }
    assert_eq!(
        home.read("work/feed/events.jsonl")
            .matches("acknowledged")
            .count(),
        21
    );
}

/// One list, then empty lists. Only the oldest of 21 has a confirmed resolution.
fn missing_pages(count: usize) -> (Home, Asked) {
    use serde_json::json;
    let initial = std::sync::atomic::AtomicBool::new(true);
    let (api, asked) = serve(move |line, _| {
        if line.contains("/users/me") {
            ok(r#"{"user":{"id":"U1"}}"#)
        } else if line.contains("/log_entries") {
            ok(r#"{"log_entries":[]}"#)
        } else if line.contains("/incidents?") {
            let n = if initial.swap(false, std::sync::atomic::Ordering::Relaxed) {
                count
            } else {
                0
            };
            let pages = (0..n)
                .map(|i| {
                    json!({
                        "id": format!("P{i:02}"), "title":"synthetic-canary", "status":"triggered",
                        "created_at": format!("2026-10-20T08:{i:02}:00Z")
                    })
                })
                .collect::<Vec<_>>();
            ok(&json!({"incidents":pages}).to_string())
        } else if line.contains("/incidents/P00 ") && count == 21 {
            ok(
                r#"{"incident":{"id":"P00","status":"resolved","created_at":"2026-10-20T08:00:00Z"}}"#,
            )
        } else {
            NOT_FOUND.into()
        }
    });
    let home = Home::new(&[
        SETTINGS,
        PLAIN,
        ("day/watch.json", r#"{"state":"on"}"#),
        (
            "work/tasks.yaml",
            "tasks:\n- {id: t1, title: Sample, status: open, source: user}\n",
        ),
    ]);
    home.write(
        "work/connectors.yaml",
        &format!("connectors:\n- {{kind: pagerduty, api: '{api}', token: 'env:SYNTH_TOKEN'}}\n"),
    );
    pull_pages(&home, NOW);
    (home, asked)
}

fn watch_pages(home: &Home) -> String {
    let _ = std::fs::remove_file(home.data.join("day/cursors.json"));
    let (code, out, err) = home.run_with(
        NOW,
        &[TOKEN, ("CAREERBREW_NOTIFY", "off")],
        &["__day-watch", "--interval=1", "--turns=1"],
    );
    assert_eq!(code, 0);
    for message in [&out, &err, &home.read("logs/events.jsonl")] {
        assert!(!message.contains("synthetic-canary") && !message.contains(TOKEN.1));
    }
    assert_eq!(out.matches("could not be checked").count(), 1, "{out}");
    out
}

#[test]
fn watcher_reports_unchecked_pages_once() {
    let (home, _) = missing_pages(3);
    let out = watch_pages(&home);
    assert!(out.contains("3 pages could not be checked (HTTP 404)"));
    assert!(out.contains("careerbrew data show work/feed/unchecked.json"));
    assert!(!out.contains("pagerduty:P"));
}

fn assert_page_health(home: &Home, reason: &str) {
    for path in ["/api/today", "/api/setup"] {
        let (status, body) = home.get(NOW, path).unwrap();
        assert_eq!(status, 200);
        let rows = if path == "/api/today" {
            &body["feed_health"]["sources"]
        } else {
            &body["connectors"]
        };
        assert!(rows.to_string().contains(reason), "{path}");
        assert!(!rows.to_string().contains("synthetic-canary"));
    }
}

#[test]
fn watcher_keeps_a_whole_check_failure_visible_until_recovery() {
    let (home, _) = missing_pages(3);
    // The list succeeds, but the follow-up cannot save its result.
    let path = home.data.join("work/feed/unchecked.json");
    std::fs::create_dir(&path).unwrap();
    let out = watch_pages(&home);
    assert!(out.contains("missing pages could not be checked"));
    assert!(out.contains("The next pull tries again"));
    assert_page_health(&home, "missing pages could not be checked");
    std::fs::remove_dir(path).unwrap();
    let out = watch_pages(&home);
    assert!(out.contains("3 pages could not be checked"));
    assert_page_health(&home, "3 pages could not be checked");
    assert!(!home
        .read("work/feed/source-errors.json")
        .contains("missing pages could not be checked"));
}

#[test]
fn twenty_persistent_not_found_answers_do_not_starve_the_oldest_page() {
    let (home, asked) = missing_pages(21);
    for turn in 1..=2 {
        asked.lock().unwrap().clear();
        let out = watch_pages(&home);
        let requests = asked.lock().unwrap();
        let details = requests
            .iter()
            .filter(|line| line.contains("/incidents/"))
            .collect::<Vec<_>>();
        assert_eq!(details.len(), 20);
        if turn == 1 {
            assert!(out.contains("21 pages could not be checked"));
            assert!(details[0].contains("/incidents/P20 "));
            assert!(details.iter().all(|line| !line.contains("/incidents/P00 ")));
        } else {
            assert!(details[0].contains("/incidents/P00 "));
            assert!(out.contains("20 pages could not be checked"));
        }
    }
    let (_, asks) = home.get(NOW, "/api/feed/asks").unwrap();
    assert_eq!(asks["total"], 20);
    let ids = home.read("work/feed/unchecked.json");
    assert!(!ids.contains("pagerduty:P00"));
    for i in 1..=20 {
        assert!(ids.contains(&format!("pagerduty:P{i:02}")));
    }
    assert!(home.read("work/feed/events.jsonl").lines().any(|line| {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        row["id"] == "pagerduty:P00" && row["status"] == "resolved"
    }));
}

/// `count` numbered rows, as `row` writes each one.
fn numbered(count: usize, row: impl Fn(usize) -> String) -> String {
    (0..count).map(row).collect::<Vec<_>>().join(",")
}

fn documents(first: usize, count: usize, next: &str) -> String {
    let files = numbered(count, |n| {
        format!(r#"{{"id":"d{0}","name":"synthetic note {0}"}}"#, first + n)
    });
    format!(r#"{{{next}"files":[{files}]}}"#)
}

fn meetings(first: usize, count: usize, next: &str) -> String {
    let rows = numbered(count, |n| format!(r#"{{"uuid":"z{}"}}"#, first + n));
    format!(r#"{{{next}"meetings":[{rows}]}}"#)
}

fn thanks(first: usize, count: usize) -> String {
    let rows = numbered(count, |n| {
        format!(r#"{{"ts":"17635{:05}.000100"}}"#, first + n)
    });
    format!(r#"{{"ok":true,"messages":{{"paging":{{"pages":2}},"matches":[{rows}]}}}}"#)
}

/// `work collect` over recorded Slack, Drive and Zoom answers.
fn collected(answers: &[(&str, String)]) -> (i32, String) {
    let home = Home::new(&[SETTINGS, PLAIN]);
    home.write(
        "work/connectors.yaml",
        "connectors:\n\
         - {kind: slack, token: 'env:SYNTH_TOKEN'}\n\
         - {kind: gdocs, token: 'env:SYNTH_TOKEN'}\n\
         - {kind: zoom, token: 'env:SYNTH_TOKEN'}\n",
    );
    for (name, body) in answers {
        home.write(&format!("answers/{name}.json"), body);
    }
    let answers = home.data.join("answers");
    let envs = [
        TOKEN,
        ("CAREERBREW_HTTP_FIXTURES", answers.to_str().unwrap()),
    ];
    let (code, out, err) = home.run_with(NOW, &envs, &["work", "collect"]);
    assert!(err.is_empty(), "{out}{err}");
    (code, out)
}

const SLACK: &str = "slack.com/api_search.messages";
const DRIVE: &str = "www.googleapis.com/drive_v3_files";
const ZOOM: &str = "api.zoom.us/v2_users_me_meetings";

#[test]
fn slack_drive_and_zoom_read_the_second_page() {
    let more = r#""nextPageToken":"p2","#;
    let zoom_more = r#""next_page_token":"p2","#;
    let (code, out) = collected(&[
        (SLACK, thanks(0, 100)),
        (&format!("{SLACK}@page=2"), thanks(100, 1)),
        (DRIVE, documents(0, 200, more)),
        (&format!("{DRIVE}@pageToken=p2"), documents(200, 1, "")),
        (ZOOM, meetings(0, 300, zoom_more)),
        (&format!("{ZOOM}@next_page_token=p2"), meetings(300, 1, "")),
    ]);
    assert_eq!(code, 0, "{out}");

    assert!(out.contains("evidence: 603 new"), "{out}");
    assert!(!out.contains("note:"), "{out}");
}

#[test]
fn a_cut_or_failed_later_page_is_named_for_its_source() {
    let more = r#""nextPageToken":"p2","#;
    let zoom_more = r#""next_page_token":"p2","#;
    let failed = r#"{"__status":503,"__reason":"Service Unavailable"}"#.to_owned();
    let (code, out) = collected(&[
        (SLACK, thanks(0, 1)),
        (&format!("{SLACK}@page=2"), failed.clone()),
        (DRIVE, documents(0, 1, more)),
        // Every page names the next one.
        (&format!("{DRIVE}@pageToken=p2"), documents(1, 1, more)),
        (ZOOM, meetings(0, 1, zoom_more)),
        (&format!("{ZOOM}@next_page_token=p2"), failed),
    ]);
    assert_eq!(code, 1, "{out}");

    for kind in ["slack", "gdocs", "zoom"] {
        assert!(out.contains(&format!("source {kind}: failed")), "{out}");
    }
    assert!(out.contains("evidence: 4 new"), "{out}");
    assert!(
        out.contains("note: gdocs: the list of documents was cut"),
        "{out}"
    );
    for list in ["slack: the list of messages", "zoom: the list of meetings"] {
        let note = format!("note: {list} is not complete: HTTP Error 503: fixture");
        assert!(out.contains(&note), "{out}");
    }
}

#[test]
fn research_covers_every_link_of_the_original() {
    let home = Home::new(&[SETTINGS, PLAIN]);
    let long = format!("https://example.com/{}", "a".repeat(600));
    let mut links: Vec<String> = (1..=20)
        .map(|n| format!("https://example.com/{n}"))
        .collect();
    links.push(long);
    let event = format!(
        r#"{{"id":"e1","title":"Reading","text":"{}","actor":"me","at":"{PAGED_AT}"}}"#,
        links.join(" ")
    );
    home.write("events.json", &event);
    let entries = |count: usize| {
        let rows: Vec<String> = links[..count]
            .iter()
            .map(|url| format!(r#"{{"url":"{url}","summary":"synthetic"}}"#))
            .collect();
        format!("[{}]", rows.join(","))
    };
    home.write("twenty.json", &entries(20));
    home.write("all.json", &entries(21));
    let path = |name: &str| home.data.join(name).to_str().unwrap().to_owned();
    home.ok(NOW, &["work", "feed", "add", &path("events.json")]);

    let (code, out, err) = home.run(
        NOW,
        &["work", "feed", "research", "e1", &path("twenty.json")],
    );
    assert_ne!(code, 0, "{out}{err}");
    assert!(out.contains("1 link(s) not researched"), "{out}{err}");
    let pending = home.ok(NOW, &["work", "feed", "links", "--pending"]);
    assert!(
        pending.contains("21 link(s) not researched yet"),
        "{pending}"
    );

    home.ok(NOW, &["work", "feed", "research", "e1", &path("all.json")]);
    let pending = home.ok(NOW, &["work", "feed", "links", "--pending"]);
    assert!(pending.contains("no kept event with links"), "{pending}");
}

#[test]
fn a_live_source_with_a_failed_later_page_is_not_stored() {
    let (api, _) = serve(|line, own| {
        if line.contains("/me ") {
            ok(r#"{"mail":"synth@example.test"}"#)
        } else if line.contains("calendarView") {
            ok(r#"{"value":[]}"#)
        } else if line.contains("skip") {
            unavailable()
        } else {
            outlook_page("mail", &format!("{own}/me/messages?$skip=1"))
        }
    });
    for (required, want) in [(true, 1), (false, 0)] {
        let home = Home::new(&[
            SETTINGS,
            PLAIN,
            ("work/live/state.json", r#"{"running": true}"#),
        ]);
        feed(&home, "outlook", &api);
        home.write(
            "work/live-sources.yaml",
            &format!("sources:\n- {{name: chat, kind: chat, required: {required}, adapter: connector, connector: outlook}}\n"),
        );

        let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "live", "cycle"]);

        assert_eq!(code, want, "{required}: {out}{err}");
        let failed = format!("error: outlook: the list of mail {CUT_BY_503}");
        assert!(out.contains(&failed), "{out}{err}");
        assert_eq!(out.contains("not_stored  chat:"), required, "{out}");
        let saved = std::fs::read_to_string(home.data.join("work/live/cycles.jsonl")).unwrap();
        // The first page is saved, and the cursor stays before the unread one.
        assert!(
            saved.contains(r#""new": 1"#) || saved.contains(r#""new":1"#),
            "{saved}"
        );
        assert!(!saved.contains(r#""cursor""#), "{saved}");
    }
}

#[test]
fn the_feed_keeps_the_page_action_read_before_a_failed_log_page() {
    let (api, _) = serve(|line, _| {
        if line.contains("/users/me") {
            ok(r#"{"user":{"id":"U1"}}"#)
        } else if !line.contains("/log_entries") {
            ok(r#"{"incidents":[],"more":false}"#)
        } else if line.contains("offset=1") {
            unavailable()
        } else {
            ok(&format!(
                r#"{{"log_entries":[{{"id":"L1","type":"acknowledge_log_entry","created_at":"{PAGED_AT}","agent":{{"id":"U1"}},"incident":{{"id":"P1","summary":"synthetic page"}}}}],"more":true}}"#
            ))
        }
    });

    let out = pulled("pagerduty", &api);

    assert!(out.contains("1 new, 0 updated, 0 error(s)"), "{out}");
    let note = format!("note: pagerduty: the list of incident actions {CUT_BY_503}");
    assert!(out.contains(&note), "{out}");
}

#[test]
fn a_bad_row_on_a_later_page_keeps_the_earlier_rows() {
    let more = r#""nextPageToken":"p2","#;
    let (code, out) = collected(&[
        (SLACK, thanks(0, 1)),
        (
            &format!("{SLACK}@page=2"),
            r#"{"ok":true,"messages":{"matches":[{}]}}"#.to_owned(),
        ),
        (DRIVE, documents(0, 1, more)),
        (
            &format!("{DRIVE}@pageToken=p2"),
            r#"{"files":[{"name":"synthetic note"}]}"#.to_owned(),
        ),
        (ZOOM, meetings(0, 1, "")),
    ]);
    assert_eq!(code, 1, "{out}");

    assert!(out.contains("evidence: 3 new"), "{out}");
    for list in [
        "slack: the list of messages",
        "gdocs: the list of documents",
    ] {
        let note = format!("note: {list} is not complete:");
        assert!(out.contains(&note), "{out}");
    }
}

#[test]
fn a_cut_mail_page_keeps_the_live_cursor_and_reports_incomplete_coverage() {
    // Intentional difference from Python: partial mail cannot advance the cursor.
    let (api, _) = serve(|line, _| {
        if line.contains("/me ") {
            ok(r#"{"mail":"synth@example.test"}"#)
        } else if line.contains("calendarView") {
            ok(r#"{"value":[]}"#)
        } else {
            outlook_page("mail", "https://elsewhere.invalid/me/messages")
        }
    });
    let home = Home::new(&[
        SETTINGS, PLAIN,
        ("work/live/state.json", r#"{"running":true,"cursors":{"chat":"2026-10-18T00:00:00Z"}}"#),
        ("work/live-sources.yaml", "sources:\n- {name: chat, kind: chat, required: true, adapter: connector, connector: outlook}\n"),
    ]);
    feed(&home, "outlook", &api);
    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "live", "cycle"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.contains("error: outlook: the list of mail was cut"),
        "{out}"
    );
    let state: serde_json::Value =
        serde_json::from_str(&home.read("work/live/state.json")).unwrap();
    assert_eq!(state["cursors"]["chat"], "2026-10-18T00:00:00Z");
    let cycle: serde_json::Value =
        serde_json::from_str(&home.read("work/live/cycles.jsonl")).unwrap();
    assert_eq!(cycle["sources"]["chat"]["new"], 1);
}

fn prep_calendar(api: &str, ics: bool) -> String {
    let home = Home::new(&[(
        "settings.yaml",
        "timezone: Etc/UTC\nrun_pages: false\none_to_one_prep: true\n",
    )]);
    if ics {
        let link = "calendars: [{kind: ics, url: env:SYNTH_ICS}]\n";
        home.write("day/calendars.yaml", link);
    } else {
        feed(&home, "outlook", api);
    }
    let repo = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let (code, out, err) = home.run_with(
        NOW,
        &[TOKEN, ("SYNTH_ICS", api), ("CAREERBREW_REPO_DIR", repo)],
        &["work", "proofs", "list", "--prep"],
    );
    assert_eq!(code, 0, "{out}{err}");
    home.read("work/one-to-one/prep-2026-10-20.md")
}

#[test]
fn prep_reads_the_entire_empty_calendar_in_one_request() {
    let (api, asked) = serve(|_, _| ok(r#"{"value":[]}"#));
    prep_calendar(&api, false);
    let requests = asked.lock().unwrap();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(
        requests[0].contains("/me/calendarView?startDateTime=2026-09-15"),
        "{requests:?}"
    );
    assert!(
        requests[0].contains("endDateTime=2026-11-17"),
        "{requests:?}"
    );
}

#[test]
fn prep_finds_a_one_to_one_on_the_second_calendar_page() {
    let (api, asked) = serve(|line, own| {
        if line.contains("skip=1") {
            let meeting = r#"{"subject":"1:1","start":{"dateTime":"2026-10-21T10:00:00"},"end":{"dateTime":"2026-10-21T11:00:00"}}"#;
            return ok(&format!(r#"{{"value":[{meeting}]}}"#));
        }
        let next = format!("{own}/me/calendarView?skip=1");
        ok(&format!(r#"{{"value":[],"@odata.nextLink":"{next}"}}"#))
    });
    assert!(prep_calendar(&api, false).contains("Next one-to-one: 2026-10-21 10:00"));
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn prep_reports_a_failed_ics_subscription() {
    assert!(prep_calendar(&closed_port(), true).contains("cannot be confirmed"));
}

/// Intentional difference from Python (#3279): only complete searches replace the count.
#[test]
fn incomplete_review_search_keeps_two_reviews() {
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let (api, _) = serve(move |line, own| {
        if line.contains("reviewed-by") {
            let round = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let pull = |n: usize| serde_json::json!({"repository_url":format!("{own}/repos/synth/app"),"number":n});
            let items = if round == 1 {
                vec![pull(1), pull(2)]
            } else {
                vec![pull(1)]
            };
            let answer = serde_json::json!({
                "items": items,
                "total_count": if round == 3 {1} else {2},
                "incomplete_results": round == 2 || round == 3,
            });
            ok(&answer.to_string())
        } else if line.contains("/reviews") {
            ok(r#"[{"user":{"login":"synth"},"submitted_at":"2026-10-20T08:00:00Z"}]"#)
        } else {
            ok(r#"{"items":[]}"#)
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(&home, &[&api]);
    for failed in [false, true, true, true] {
        let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);
        let saved = home.read("work/evidence.jsonl");
        assert!(saved.contains("Reviewed 2 pull requests"), "{saved}");
        assert!(!saved.contains("Reviewed 1 pull requests"));
        assert_eq!(
            out.contains("The review search was incomplete."),
            failed,
            "{out}{err}"
        );
        assert_eq!(code, i32::from(failed), "{out}{err}");
    }
}

#[test]
fn short_pull_search_keeps_the_individual_pull() {
    let (api, _) = serve(|line, _| {
        if line.contains("reviewed-by") {
            ok(r#"{"items":[]}"#)
        } else {
            ok(&pulls(1, 1, 2))
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    sources(&home, &[&api]);
    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.contains("The pull request search was incomplete."),
        "{out}"
    );
    assert!(home
        .read("work/evidence.jsonl")
        .contains("synthetic change 1"));
}

/// Intentional difference from Python (#3279): event 101 still counts.
#[test]
fn prep_finds_a_busy_one_to_one_after_a_hundred_free_events() {
    let (api, _) = serve(|_, _| {
        let free = r#"{"showAs":"free","start":{"dateTime":"2026-10-21T08:00:00"},"end":{"dateTime":"2026-10-21T09:00:00"}}"#;
        let meeting = r#"{"subject":"1:1","showAs":"busy","start":{"dateTime":"2026-10-21T14:00:00"},"end":{"dateTime":"2026-10-21T14:30:00"}}"#;
        ok(&format!(
            r#"{{"value":[{},{meeting}]}}"#,
            vec![free; 100].join(",")
        ))
    });
    let page = prep_calendar(&api, false);
    assert!(
        page.contains("Next one-to-one: 2026-10-21 14:00, 1:1"),
        "{page}"
    );
}

/// An unfinished list cannot publish a total, even when the last page was readable.
#[test]
fn missing_jira_page_token_and_pagerduty_page_limit_preserve_totals() {
    let (api, _) = serve(|line, _| {
        if line.contains("/myself") {
            ok("{}")
        } else if line.contains("/search/jql") {
            ok(r#"{"issues":[],"isLast":false}"#)
        } else if line.contains("/users/me") {
            ok(r#"{"user":{"id":"U1"}}"#)
        } else {
            ok(r#"{"log_entries":[],"more":true}"#)
        }
    });
    let home = Home::new(&[SETTINGS, PLAIN]);
    home.write("work/sources.yaml", &format!(
        "sources:\n- {{kind: jira, base_url: '{api}', email: synth@example.test, token: 'env:SYNTH_TOKEN'}}\n- {{kind: pagerduty, api: '{api}', token: 'env:SYNTH_TOKEN'}}\n"
    ));
    let prior = r#"{"jira":3,"pagerduty":7}"#;
    home.write("work/collect-counts.json", prior);
    let (code, out, err) = home.run_with(NOW, &[TOKEN], &["work", "collect"]);
    assert_eq!(code, 1, "{out}{err}");
    for kind in ["jira", "pagerduty"] {
        assert!(out.contains(&format!("source {kind}: failed")), "{out}");
        assert!(out.contains(&format!("note: {kind}: the list")), "{out}");
    }
    assert_eq!(home.read("work/collect-counts.json").trim(), prior);
}
