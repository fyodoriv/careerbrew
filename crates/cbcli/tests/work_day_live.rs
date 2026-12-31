//! Work day cases that no recording can hold, checked against fixed facts
//! (`common/facts.rs`, #2247): a first `day end` prints the write time of a
//! file that it has just made, a `day run` prints the commit of its checkout,
//! and the GitHub recheck cases serve from a random local port.
mod common;
#[path = "common/day_checkout.rs"]
mod day_checkout;
#[path = "common/facts.rs"]
mod facts;
#[path = "python_need/used.rs"]
mod used;

use common::*;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const PAGES_OFF: &[(&str, &str)] = &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")];

/// Writes one data-root file into the live home and its snapshot, after
/// the setup commands (they print with `say`, so they need a profile that
/// Python can read).
fn plant(home: &Home, rel: &str, text: &str) {
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let path = root.join("data").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

#[test]
fn first_day_end_matches_python_with_a_calendar_and_evidence_sources() {
    strict(NOW);
    let mut home = facts::prepare(&Setup {
        id: "end-local-calendar-and-connectors",
        cli: &[],
        files: PAGES_OFF,
    });
    let calendar = home._dir.path().join("work.ics");
    std::fs::write(
        &calendar,
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nBEGIN:VEVENT\r\nUID:synthetic\r\nDTSTART:20261120T140000Z\r\nDTEND:20261120T150000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    home.fixture.push_str("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nBEGIN:VEVENT\r\nUID:synthetic\r\nDTSTART:20261120T140000Z\r\nDTEND:20261120T150000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    plant(
        &home,
        "day/calendars.yaml",
        &format!(
            "calendars:\n- kind: ics\n  path: '{}'\n",
            calendar.display()
        ),
    );
    plant(&home, "work/sources.yaml", "sources: [{kind: gh}]\n");
    plant(
        &home,
        "work/connectors.yaml",
        "connectors: [{kind: slack}]\n",
    );
    // A fixed wall clock also controls the day-log planner.
    with_env(&mut home, "TZ", "Etc/UTC");
    let end = facts::check(
        &home,
        &["day", "end", "--json"],
        "first end with calendar and sources",
    );
    assert_eq!(end.code, Some(0), "{end:?}");
}

#[test]
fn first_day_end_grades_the_selected_team_target_with_a_personal_override() {
    strict(NOW);
    let home = facts::prepare(&Setup {
        id: "end-team-target",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "run_pages: false\nselected_team: sample-team\n",
            ),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  target_level: staff\n  feed_ask_overdue_hours: 5\n",
            ),
        ],
    });
    let args = ["day", "end", "--json"];
    let staff = facts::check(&home, &args, "team grading target");
    assert!(staff
        .events
        .iter()
        .any(|row| row.contains("work.ladder_grade")));
    plant(
        &home,
        "settings.yaml",
        "run_pages: false\nselected_team: sample-team\ntarget_level: synthetic-unknown\n",
    );
    let unknown = facts::check(&home, &args, "personal grading target");
    assert_eq!(unknown.code, Some(0));
    assert!(unknown
        .events
        .iter()
        .all(|row| !row.contains("work.ladder_grade")));
    plant(
        &home,
        "plugins/sample/teams.yaml",
        "sample-team:\n  feed_ask_overdue_hours: 5\n",
    );
    plant(
        &home,
        "settings.yaml",
        "run_pages: false\nselected_team: sample-team\n",
    );
    let overdue = facts::check(&home, &args, "team ask aging does not change day end");
    assert_eq!(overdue.code, Some(0));
}

#[test]
fn first_day_end_grades_against_the_plugin_ladder() {
    strict(NOW);
    let home = facts::prepare(&Setup {
        id: "end-plugin-ladder",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\nselected_team: sample-team\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\nprovides:\n  ladders: ladders/*.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  ladder: sample-eng\n  target_level: one\n",
            ),
            (
                "plugins/sample/ladders/engineering.yaml",
                "id: sample-eng\nlevels: [one]\ncompetencies:\n- {id: review, name: Review, weight: 1, signals: {}, expect: {one: 1}}\n",
            ),
        ],
    });
    let end = facts::check(
        &home,
        &["day", "end", "--json"],
        "first end grades against the selected plugin ladder",
    );
    assert_eq!(end.code, Some(0));
    assert!(end
        .events
        .iter()
        .any(|row| row.contains("work.ladder_grade") && row.contains("none\": 1")));
}

#[test]
fn first_day_end_matches_python_with_a_recorded_outlook_calendar() {
    strict(NOW);
    let mut home = facts::prepare(&Setup {
        id: "end-outlook-calendar",
        cli: &[],
        files: PAGES_OFF,
    });
    let fixtures = home._dir.path().join("outlook-http");
    let graph = fixtures.join("graph.microsoft.com");
    std::fs::create_dir_all(&graph).unwrap();
    std::fs::write(
        graph.join("v1.0_me_calendarView.json"),
        r#"{"value":[{"id":"synthetic-meeting","subject":"Synthetic review","start":{"dateTime":"2026-11-20T14:30:00.0000000"},"end":{"dateTime":"2026-11-20T15:00:00.0000000"},"showAs":"busy"}]}"#,
    )
    .unwrap();
    home.fixture.push_str(r#"{"value":[{"id":"synthetic-meeting","subject":"Synthetic review","start":{"dateTime":"2026-11-20T14:30:00.0000000"},"end":{"dateTime":"2026-11-20T15:00:00.0000000"},"showAs":"busy"}]}"#);
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut home, "SYNTHETIC_OUTLOOK", "synthetic");
    let args = ["day", "end", "--json"];
    plant(
        &home,
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}\n",
    );
    let end = facts::check(&home, &args, "first end reads Outlook calendar events");
    assert_eq!(end.code, Some(0));
    let login = fixtures.join("login.microsoftonline.com");
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(
        login.join("organizations_oauth2_v2.0_token.json"),
        r#"{"access_token":"synthetic-access","expires_in":3600}"#,
    )
    .unwrap();
    plant(&home, "work/outlook-auth.json", "{\"reconnect\": true}");
    plant(
        &home,
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, auth: device, client_id: synthetic, token: 'env:SYNTHETIC_OUTLOOK'}\n",
    );
    let device = facts::check(&home, &args, "first end refreshes Outlook sign-in");
    assert_eq!(device.code, Some(0));
    std::fs::write(
        graph.join("v1.0_me_calendarView.json"),
        r#"{"__status":503}"#,
    )
    .unwrap();
    let failed_calendar = facts::check(
        &home,
        &args,
        "day end saves after a Graph outage following refresh",
    );
    assert_eq!(failed_calendar.code, Some(0));
    assert!(failed_calendar
        .events
        .iter()
        .any(|row| row.contains("calendar.error")
            && row.contains("httperror")
            && row.contains("graph")));
    assert!(failed_calendar
        .files
        .iter()
        .any(|file| file.starts_with("day/work-2026-11-20.json ")));
    assert!(failed_calendar
        .files
        .iter()
        .any(|file| file.starts_with("work/outlook-auth.json ")));

    std::fs::write(graph.join("v1.0_me_calendarView.json"), r#"{"value":[]}"#).unwrap();
    plant(&home, "work/connectors.yaml", "connectors: []\n");
    plant(
        &home,
        "plugins.lock.json",
        r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
    );
    plant(
        &home,
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: '1'\nprovides: {evidence_sources: sources.yaml}\n",
    );
    plant(
        &home,
        "plugins/sample/sources.yaml",
        "sources: [{kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}]\n",
    );
    let plugin = facts::check(&home, &args, "first end reads a plugin Outlook calendar");
    assert_eq!(plugin.code, Some(0));
}

/// Both clients trust this test's CA through their regular certificate loader.
fn review_test_tls(dir: &std::path::Path) -> std::sync::Arc<rustls::ServerConfig> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};

    let openssl = |args: &[&str]| {
        let out = std::process::Command::new("openssl")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    // Own settings: the system's may already mark a CA, and an old openssl
    // then writes `basicConstraints` twice, which rustls refuses (#1934).
    std::fs::write(
        dir.join("ca.cnf"),
        "[req]\ndistinguished_name=name\n[name]\n[ca]\nbasicConstraints=critical,CA:TRUE\n",
    )
    .unwrap();
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "2",
        "-subj",
        "/CN=Careerbrew Test CA",
        "-config",
        "ca.cnf",
        "-extensions",
        "ca",
        "-keyout",
        "ca.key",
        "-out",
        "ca.pem",
    ]);
    openssl(&[
        "req",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-subj",
        "/CN=localhost",
        "-keyout",
        "server.key",
        "-out",
        "server.csr",
    ]);
    std::fs::write(
        dir.join("server.ext"),
        "subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();
    openssl(&[
        "x509",
        "-req",
        "-in",
        "server.csr",
        "-CA",
        "ca.pem",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-days",
        "2",
        "-extfile",
        "server.ext",
        "-out",
        "server.pem",
    ]);
    let cert = CertificateDer::from_pem_file(dir.join("server.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap();
    std::sync::Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
    )
}

#[test]
fn first_day_end_uses_the_team_pm_title() {
    strict(NOW);
    let home = facts::prepare(&Setup {
        id: "end-team-pm-title",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "run_pages: false\nselected_team: sample-team\n",
            ),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  pm_report_title: Synthetic team update\n  pm_email: ignored@example.com\n",
            ),
        ],
    });
    let end = facts::check(
        &home,
        &["day", "end", "--json"],
        "first end with a team PM title",
    );
    assert_eq!(end.code, Some(0));
}

#[test]
fn first_day_end_uses_personal_pm_settings_when_the_team_declares_only_delivery() {
    strict(NOW);
    let home = facts::prepare(&Setup {
        id: "end-team-pm-delivery",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\nselected_team: sample-team\npm_report_title: Personal update\npm_send_via: email\npm_email: personal@example.com\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  pm_send_via: slack\n  pm_slack: synthetic-channel\n",
            ),
        ],
    });
    let end = facts::check(
        &home,
        &["day", "end", "--json"],
        "team delivery does not override personal PM settings",
    );
    assert_eq!(end.code, Some(0));
    let args = ["day", "end"];
    let native = facts::check_run(
        &home,
        "the report on a terminal",
        || native_terminal(&home, &args),
        |got| got.files.clear(),
    );
    assert_eq!(native.code, Some(0));
    assert!(native.stdout.contains("Personal update 2026-11-20"));
}

#[test]
fn github_review_recheck_refuses_live_same_and_cross_origin_redirects() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    strict(NOW);
    let mut home = facts::prepare(&Setup {
        id: "questions-review-redirect",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","rows":[],"handled":{},"questions":[{"id":"q-review","step":"/careerbrew","text":"Ask for review","options":[],"pick":"","createdAt":"2026-11-20T08:00:00+00:00","recheck":"careerbrew:review-pr https://127.0.0.1/sample/widget/pull/7","source":"agent","closed":"","closedAt":""}]}"#,
            ),
        ],
    });
    let certs = tempfile::tempdir().unwrap();
    let tls = review_test_tls(certs.path());
    with_env(
        &mut home,
        "SSL_CERT_FILE",
        certs.path().join("ca.pem").to_str().unwrap(),
    );
    with_env(&mut home, "NO_PROXY", "*");
    with_env(&mut home, "SYNTH_REVIEW_TOKEN", "synthetic-review");

    for (status, cross) in [("307 Temporary Redirect", false), ("302 Found", true)] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        plant(
            &home,
            "work/connectors.yaml",
            &format!("connectors: [{{kind: github, api: 'https://{address}', token: 'env:SYNTH_REVIEW_TOKEN'}}]\n"),
        );
        let location = if cross {
            format!("https://localhost:{}/redirected", address.port())
        } else {
            "/redirected".into()
        };
        let tls = tls.clone();
        let (stop, stopped) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(20);
            let mut requests = Vec::new();
            while Instant::now() < end {
                let stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        match stopped.recv_timeout(Duration::from_millis(5)) {
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                            _ => break,
                        }
                    }
                    Err(error) => panic!("review API accept: {error}"),
                };
                // An accepted socket can inherit the listener's nonblocking mode.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut stream = rustls::StreamOwned::new(
                    rustls::ServerConnection::new(tls.clone()).unwrap(),
                    stream,
                );
                let mut reader = BufReader::new(&mut stream);
                let mut request = String::new();
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap() != 0 && line != "\r\n" {
                    request.push_str(&line);
                    line.clear();
                }
                let first = request.starts_with("GET /repos/sample/widget/pulls/7 ");
                requests.push((
                    first,
                    request
                        .to_ascii_lowercase()
                        .contains("authorization: bearer synthetic-review\r\n"),
                ));
                if first {
                    write!(stream, "HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    let closed = r#"{"html_url":"https://127.0.0.1/sample/widget/pull/7","number":7,"merged":false,"state":"closed"}"#;
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{closed}", closed.len()).unwrap();
                }
                stream.flush().unwrap();
                stream.conn.send_close_notify();
                let _ = stream.flush();
            }
            requests
        });

        let out = facts::check_run(
            &home,
            status,
            || {
                observe(
                    &home,
                    &["day", "question", "recheck", "--json"],
                    &Side::Native,
                )
            },
            // The connector file names a random port.
            |got| {
                for line in &mut got.files {
                    if line.starts_with("work/connectors.yaml ") {
                        line.truncate("work/connectors.yaml".len());
                    }
                }
            },
        );
        let _ = stop.send(());
        assert_eq!(
            server.join().unwrap(),
            [(true, true)],
            "{status}: only the original authenticated requests may reach the server"
        );
        assert!(
            out.stdout
                .contains("review recheck: could not verify PR state"),
            "{out:?}"
        );
        let day = std::fs::read_to_string(home.data.join("day/work-2026-11-20.json")).unwrap();
        let day: serde_json::Value = serde_json::from_str(&day).unwrap();
        assert_eq!(day["questions"][0]["closed"], "");
    }
}

#[test]
fn github_review_recheck_uses_the_https_proxy_without_sending_the_bearer_to_it() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    strict(NOW);
    let mut home = facts::prepare(&Setup {
        id: "questions-review-proxy",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/connectors.yaml",
                "connectors: [{kind: github, api: 'https://api.example.com', token: 'env:SYNTH_REVIEW_TOKEN'}]\n",
            ),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","rows":[],"handled":{},"questions":[{"id":"q-review","step":"/careerbrew","text":"Ask for review","options":[],"pick":"","createdAt":"2026-11-20T08:00:00+00:00","recheck":"careerbrew:review-pr https://example.com/sample/widget/pull/7","source":"agent","closed":"","closedAt":""}]}"#,
            ),
        ],
    });
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    with_env(
        &mut home,
        "https_proxy",
        &format!("http://{}", listener.local_addr().unwrap()),
    );
    with_env(&mut home, "NO_PROXY", "api.example.com:8443");
    with_env(&mut home, "SYNTH_REVIEW_TOKEN", "synthetic-review");
    let proxy = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(10);
        let mut count = 0;
        while count < 1 && Instant::now() < end {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    // An accepted socket can inherit the listener's nonblocking mode.
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut reader = BufReader::new(&stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    assert!(line.starts_with("CONNECT api.example.com:443 "));
                    while !line.trim().is_empty() {
                        assert!(!line.to_lowercase().starts_with("authorization:"));
                        assert!(!line.contains("synthetic-review"));
                        line.clear();
                        if reader.read_line(&mut line).unwrap() == 0 {
                            break;
                        }
                    }
                    stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    count += 1;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("proxy accept: {error}"),
            }
        }
        count
    });
    let out = facts::check(
        &home,
        &["day", "question", "recheck", "--json"],
        "review recheck uses the proxy despite a no-proxy entry for another port",
    );
    assert!(out
        .stdout
        .contains("review recheck: could not verify PR state"));
    assert_eq!(proxy.join().unwrap(), 1);
}

#[test]
fn a_day_end_with_an_empty_session_file_matches_python() {
    strict("2026-12-03T10:00:00");
    let home = facts::prepare(&Setup {
        id: "plan-shapes",
        cli: &[],
        files: &[(".plaintext", ""), ("work/sessions.json", "{}")],
    });
    facts::check(&home, &["day", "end"], "empty session file");
}

/// `day end` accepts the records of other features in the used home (#1995).
#[test]
fn the_day_end_serves_the_used_home() {
    strict("2026-12-03T10:00:00");
    let home = facts::prepare(&Setup {
        id: "used-plan-end",
        cli: &[&["init"]],
        files: &[],
    });
    used::fill(&home);
    keep(&home);
    for args in [&["day", "end"][..], &["day", "end", "--json"]] {
        facts::check(&home, args, "used plan and end");
    }
}

/// `day end` over the same hand-written files as `step_day_rows` (#1995).
#[test]
fn the_day_end_serves_hand_written_files() {
    strict(NOW);
    for (rel, text) in [
        ("goals.yaml", ""),
        ("goals.yaml", "extra: 1\n"),
        ("day/plan-2026-11-20.json", "{}"),
        ("day/plan-2026-11-20.json", "null"),
        ("day/inbox.json", "null"),
    ] {
        let home = facts::prepare(&Setup {
            id: "hand-written-end",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
        });
        plant(&home, rel, text);
        facts::check(&home, &["day", "end"], rel);
    }
}

/// The end builds a plan over one that no command can use, skips an item that
/// is no open question, and reads a day file that is no map (#1995).
#[test]
fn the_day_end_serves_plans_and_shapes_it_cannot_use() {
    strict(NOW);
    let plan = "day/plan-2026-11-20.json";
    let inbox = "day/inbox.json";
    for (rel, text) in [
        (plan, "{"),
        (plan, "7"),
        (plan, "[1]"),
        (plan, r#""later""#),
        (plan, r#"{"schedule": "later"}"#),
        (plan, r#"{"schedule": ["later"]}"#),
        (plan, r#"{"schedule": [{}]}"#),
        // Python accepts these two.
        (plan, r#"{"schedule": ""}"#),
        (plan, r#"{"schedule": [{"task": 7}]}"#),
        (
            inbox,
            r#"{"items": [{"id": "q1", "status": "snoozed", "type": "question", "text": "sample"}]}"#,
        ),
        (
            inbox,
            r#"{"items": [{"id": "q1", "status": "open", "type": "note", "text": "x"}]}"#,
        ),
        ("day/work-2026-11-20.json", "[]"),
    ] {
        let home = facts::prepare(&Setup {
            id: "unusable-plan-end",
            cli: &[],
            files: PAGES_OFF,
        });
        plant(&home, rel, text);
        facts::check(&home, &["day", "end"], text);
    }
}

/// After hours the end keeps the log's advice over a plan it cannot use.
#[test]
fn the_day_end_keeps_the_log_advice_after_hours() {
    strict("2026-11-20T22:00:00");
    let home = facts::prepare(&Setup {
        id: "after-hours-plan-end",
        cli: &[],
        files: PAGES_OFF,
    });
    plant(
        &home,
        "work/tasks.yaml",
        "tasks:\n- id: t001\n  title: Sample\n  estimate_h: 2\n  due: 2026-11-24\n",
    );
    plant(
        &home,
        "day/plan-2026-11-20.json",
        r#"{"schedule": "later"}"#,
    );
    facts::check(&home, &["day", "end"], "after hours");
}

/// Python reads today's or yesterday's status file that is no map as empty
/// (#2413).
#[test]
fn the_day_run_and_day_update_read_a_recent_day_file_that_is_not_a_map_as_empty() {
    strict("2026-11-20T09:00:00+00:00");
    for rel in ["day/work-2026-11-20.json", "day/work-2026-11-19.json"] {
        for body in ["[\"not\", \"an\", \"object\"]", "null", "0"] {
            let home = facts::prepare(&Setup {
                id: "work-day-recent-no-map",
                cli: &[],
                files: Box::leak(Box::new([(".plaintext", ""), (rel, body)])),
            });
            for argv in [
                &["day", "run"][..],
                &["day", "update", "/careerbrew", "--status", "done"][..],
            ] {
                facts::check(&home, argv, "a recent day file that is not a map");
            }
        }
    }
}

/// Ignore shell checks and the no-upstream status of the temporary checkout.
fn without_host_state(got: &mut common::Observed) {
    if let Ok(mut plan) = serde_json::from_str::<serde_json::Value>(&got.stdout) {
        plan["start_of_day"]["preflight"] = serde_json::Value::Null;
        got.stdout = plan.to_string();
    } else {
        got.stdout = got
            .stdout
            .lines()
            .filter(|line| !line.starts_with("  warn  ") && !line.starts_with("  ok "))
            .map(|line| {
                if line.starts_with("  <repo>  ") {
                    "  <repo>".to_owned()
                } else {
                    line.replace(" 1 not touched", " 0 not touched")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    for event in &mut got.events {
        *event = event.replace("not_touched\": 1;", "not_touched\": 0;");
    }
    for line in &mut got.files {
        if line.starts_with("day/work-2026-11-20.json ") {
            line.truncate("day/work-2026-11-20.json".len());
        }
    }
}

#[test]
fn replay_keeps_unexpected_work_arguments_visible_after_the_mask() {
    let replay = |args: &str| {
        let mut got = Observed {
            code: Some(0),
            stdout: restore_retired_work_aliases(&format!(r#"{{"arguments": {{{args}}}}}"#)),
            files: vec![],
            events: vec![],
        };
        without_host_state(&mut got);
        got.stdout
    };
    let current = r#""work": "work-day", "day": "work-day""#;
    let expected = replay(current);
    assert!(expected.contains(r#""setup":"corporate-setup""#));
    for alias in ["setup", "corporate"] {
        assert_ne!(
            replay(&format!(r#"{current}, "{alias}": "corporate-setup""#)),
            expected
        );
    }
    assert_ne!(replay(r#""work": "work-day""#), expected);
}

/// Python's shlex keeps a backslash in single quotes, and its limits count
/// characters. A plugin that passes there is not refused (#2353).
#[test]
fn a_plugin_that_python_accepts_does_not_stop_the_day_run() {
    strict("2026-11-20T09:00:00+00:00");
    let manifest = format!(
        "name: steps-co\nversion: '1'\nwork_steps:\n- step: /one\n  verify: grep 'x\\' notes\n- step: /two\n  verify: test {long}\n  scope: [{wide}]\n",
        long = "\u{e9}".repeat(300),
        wide = "\u{e9}".repeat(150),
    );
    let mut home = facts::prepare(&Setup {
        id: "work-day-accepted-plugin",
        cli: &[],
        files: Box::leak(Box::new([
            (".plaintext", ""),
            (
                "plugins.lock.json",
                "{\"plugins\": {\"steps-co\": {\"name\": \"steps-co\", \"version\": \"1\", \"origin\": \"plugin:steps-co\"}}}",
            ),
            (
                "plugins/steps-co/careerbrew-plugin.yaml",
                &*Box::leak(manifest.into_boxed_str()),
            ),
        ])),
    });
    // A Mac's bash is version 3, which adds a shell trap. The saved fact is for
    // a later bash, so give that one answer here.
    if cfg!(target_os = "macos") {
        common::fake_tools(
            &mut home,
            &[(
                "bash",
                "[ \"$2\" = 'echo ${BASH_VERSINFO[0]}' ] && { echo 5; exit 0; }\nexec /bin/bash \"$@\"",
            )],
        );
    }
    for argv in [&["day", "run", "--json"][..], &["day", "start"][..]] {
        if argv[1] == "start" {
            let checkout = day_checkout::isolate(&mut home, &common::repo());
            home.aliases
                .insert(0, (checkout.display().to_string(), "<repo>"));
        }
        let native = facts::check_run(
            &home,
            "a plugin Python accepts",
            || observe(&home, argv, &Side::Native),
            without_host_state,
        );
        assert_eq!(native.code, Some(0), "{argv:?}: {native:?}");
        assert!(!native.stdout.contains("invalid manifest"), "{native:?}");
    }
}
