//! Native boundaries whose caller supplies transport or saved-input options.
use careerbrew_sources::{http, mail};
use careerbrew_voice::http::{Fixture, Reply};

#[test]
fn telemetry_send_stops_at_the_first_collector() {
    use std::{fs, process::Command};

    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    fs::create_dir(root.join("logs")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(root.join("machine.yaml"), "role: personal\n").unwrap();
    fs::write(root.join("settings.yaml"), "telemetry_consent: 'yes'\n").unwrap();
    fs::write(root.join("telemetry.json"), r#"{"telemetry_consent_time":"2000-01-01T00:00:00Z","install_id":"0123456789abcdef0123456789abcdef"}"#).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let event = serde_json::json!({
        "ts": careerbrew_cli::events::stamp(now.as_secs()),
        "event": "cli.run", "command": "review", "status": "ok",
    });
    fs::write(root.join("logs/events.jsonl"), format!("{event}\n")).unwrap();

    let other = Fixture::start(vec![Reply::Json(200, b"{}".to_vec())]).unwrap();
    let first = Fixture::start(vec![Reply::Raw(
        format!(
            "HTTP/1.0 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n",
            other.url(),
        )
        .into_bytes(),
    )])
    .unwrap();
    let ran = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["telemetry", "send"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root)
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_NOW", "2026-10-25T12:00:00Z")
        .env("DO_NOT_TRACK", "0")
        .env("CAREERBREW_POSTHOG_KEY", "phc_synthetic0000")
        .env("CAREERBREW_TELEMETRY_URL", first.url())
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(1), "{ran:?}");
    let requests = first.seen();
    assert_eq!(requests.len(), 1, "{ran:?}");
    assert_eq!(requests[0].method, "POST");
    assert!(other.seen().is_empty());
    assert!(String::from_utf8_lossy(&ran.stdout).contains("events stay queued"));
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("telemetry.json")).unwrap()).unwrap();
    assert_eq!(
        state
            .get("offset")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        0
    );
}

#[test]
fn collector_and_connector_posts_refuse_a_redirect_outside_allowed_hosts() {
    use careerbrew_sources::transport::Transport;
    let target = Fixture::start(vec![Reply::Json(200, b"{}".to_vec())]).unwrap();
    // The mapped address reaches the same listener but is outside the host list.
    let destination = target.url().replace("127.0.0.1", "[::ffff:127.0.0.1]");
    let hosts = ["example.com".to_owned()];
    assert!(http::check_host(&destination, Some(&hosts)).is_err());
    let net = Transport::Network { deadline: None };
    for method in ["collector", "post", "get", "calendar", "urllib"] {
        let first = Fixture::start(vec![Reply::Raw(
            format!("HTTP/1.1 302 Found\r\nLocation: {destination}\r\nContent-Length: 0\r\n\r\n")
                .into_bytes(),
        )])
        .unwrap();
        let url = first.url();
        let allowed = Some(hosts.as_slice());
        let error = match method {
            "collector" => net
                .post_collector(&url, &[], r#"{"batch":[]}"#, allowed)
                .unwrap_err(),
            "post" => net
                .post_json(&url, &[], &serde_json::json!({}), allowed)
                .unwrap_err(),
            "calendar" => net.get_calendar(&url, allowed).unwrap_err(),
            "urllib" => net.get_as_urllib(&url, &[], allowed).unwrap_err(),
            _ => net.get_json(&url, &[], allowed).unwrap_err(),
        };
        assert_eq!(error.status, Some(302), "{method}: {error:?}");
        assert_eq!(error.http_error_status(), None);
        assert_eq!(error.class, "ConnectorError");
        assert_eq!(first.seen().len(), 1);
        assert!(target.seen().is_empty());
        assert!(
            error.message.contains("allowed_hosts"),
            "{method}: {error:?}"
        );
    }
}

#[test]
fn only_an_unsigned_get_can_follow_an_allowed_change_of_origin() {
    use careerbrew_sources::transport::Transport;
    let target = Fixture::start(vec![Reply::Json(200, br#"{"ok":true}"#.to_vec())]).unwrap();
    let redirect = || {
        Fixture::start(vec![Reply::Raw(
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n",
                target.url()
            )
            .into_bytes(),
        )])
        .unwrap()
    };
    let net = Transport::Network { deadline: None };
    let hosts = ["example.com".to_owned()];
    for name in ["Authorization", "PRIVATE-TOKEN", "Cookie"] {
        let headers = [(name, "synthetic".to_owned())];
        for post in [false, true] {
            let first = redirect();
            let result = if post {
                net.post_json(&first.url(), &headers, &serde_json::json!({}), Some(&hosts))
            } else {
                net.get_json(&first.url(), &headers, Some(&hosts))
            };
            let error = result.unwrap_err();
            assert_eq!(error.status, Some(302));
            assert!(error.message.contains("carries a token"), "{error:?}");
            assert_eq!(first.seen().len(), 1);
            assert!(target.seen().is_empty());
        }
    }
    let first = redirect();
    assert_eq!(
        net.get_json(&first.url(), &[], Some(&hosts)).unwrap(),
        serde_json::json!({"ok":true})
    );
    assert_eq!(first.seen().len(), 1);
    assert_eq!(target.seen().len(), 1);
}

/// #2375: the preview and the send agree for an IPv6 collector.
#[test]
fn telemetry_send_reaches_an_ipv6_loopback_collector() {
    reaches("[::1]:0", "[::1]");
}

/// Python has no plain-HTTP rule for its collector: an IPv4 address written as
/// IPv6 is sent to.
#[test]
fn telemetry_send_reaches_a_mapped_ipv4_collector_over_plain_http() {
    reaches("127.0.0.1:0", "[::ffff:127.0.0.1]");
}

/// No machine answers here, so the send fails, and not because of plain HTTP.
#[test]
fn telemetry_send_tries_a_silent_ipv6_collector_over_plain_http() {
    use careerbrew_sources::transport::Transport;

    let url = "http://[2001:db8::1]:9/batch/";
    let home = telemetry_home();
    let preview = native(
        home.path(),
        "http://[2001:db8::1]:9",
        &["telemetry", "send", "--dry-run", "--json"],
    );
    assert!(preview.contains("\"would_send\": true"), "{preview}");
    let transport = Transport::from_env().within(std::time::Duration::from_secs(2));
    let tried = transport.post_collector(url, &[], "{}", None).unwrap_err();
    assert!(!tried.message.contains("plain HTTP"), "{tried:?}");
    let refused = transport.post_text(url, &[], "{}", None).unwrap_err();
    assert!(
        refused
            .message
            .contains("plain HTTP is refused, so 2001:db8::1 "),
        "{refused:?}"
    );
}

/// A consenting home with 1 event to send.
fn telemetry_home() -> tempfile::TempDir {
    use std::fs;

    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    fs::create_dir(root.join("logs")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(root.join("machine.yaml"), "role: personal\n").unwrap();
    fs::write(root.join("settings.yaml"), "telemetry_consent: 'yes'\n").unwrap();
    fs::write(root.join("telemetry.json"), r#"{"telemetry_consent_time":"2000-01-01T00:00:00Z","install_id":"0123456789abcdef0123456789abcdef"}"#).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let event = serde_json::json!({
        "ts": careerbrew_cli::events::stamp(now.as_secs()),
        "event": "cli.run", "command": "review", "status": "ok",
    });
    fs::write(root.join("logs/events.jsonl"), format!("{event}\n")).unwrap();
    home
}

fn native(root: &std::path::Path, url: &str, args: &[&str]) -> String {
    let ran = std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root)
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_NOW", "2026-10-25T12:00:00Z")
        .env("DO_NOT_TRACK", "0")
        .env("CAREERBREW_POSTHOG_KEY", "phc_synthetic0000")
        .env("CAREERBREW_TELEMETRY_URL", url)
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    String::from_utf8(ran.stdout).unwrap()
}

/// The preview says send, and exactly 1 batch reaches the listener at `bind`
/// through the address `named`.
fn reaches(bind: &str, named: &str) {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};

    let home = telemetry_home();
    let listener = std::net::TcpListener::bind(bind).unwrap();
    let url = format!("http://{named}:{}", listener.local_addr().unwrap().port());
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let (mut first, mut length) = (String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            sent.send(first).unwrap();
            let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
            reader.get_mut().write_all(answer).unwrap();
        }
    });
    let run = |args: &[&str]| native(home.path(), &url, args);
    let preview = run(&["telemetry", "send", "--dry-run", "--json"]);
    assert!(preview.contains("\"would_send\": true"), "{preview}");
    assert_eq!(received.try_iter().count(), 0);
    let said = run(&["telemetry", "send"]);
    let requests = received.try_iter().collect::<Vec<_>>();
    assert_eq!(requests.len(), 1, "{said}");
    assert!(requests[0].starts_with("POST /batch/ "), "{requests:?}");
}

#[test]
fn a_bracketed_host_meets_the_allowlist() {
    let listed = ["2001:db8::1".to_owned()];
    let allowed = |url| http::check_host(url, Some(&listed)).is_ok();
    assert!(allowed("https://[2001:db8::1]:8443/batch/"));
    assert!(allowed("https://[2001:db8::1]/batch/"));
    assert!(allowed("http://[::1]:8000/batch/"));
    assert!(!allowed("https://[2001:db8::2]:8443/batch/"));
    assert!(!allowed("https://[::1]evil.example/batch/"));
    // Brackets come off an IPv6 address only.
    let names = ["example.com".to_owned()];
    assert!(http::check_host("https://[example.com]/", Some(&names)).is_err());
    assert!(http::check_host("http://[127.0.0.1]/", Some(&[])).is_err());
    assert!(http::check_host("http://[localhost]/", Some(&[])).is_err());
    let refused = http::check_host("https://[2001:db8::2]:8443/", Some(&[])).unwrap_err();
    assert_eq!(
        refused.message,
        "host 2001:db8::2 is not in the plugin policy allowed_hosts"
    );
}

#[test]
fn connector_redirects_respect_scheme_origin_port_and_all_token_headers() {
    let start = "https://jira.example.com/from";
    let same = "https://jira.example.com:443/to";
    let changed_port = "https://jira.example.com:0/to";
    let changed_host = "https://wiki.example.com/to";
    let downgrade = "http://jira.example.com/to";
    let allowed = ["example.com".to_owned()];
    for name in ["Authorization", "PRIVATE-TOKEN", "Cookie"] {
        let headers = [name.to_owned()];
        assert_eq!(
            http::redirect(start, same, &headers, Some(&allowed)).unwrap(),
            same
        );
        for target in [changed_port, changed_host] {
            let error = http::redirect(start, target, &headers, Some(&allowed)).unwrap_err();
            assert!(error.message.contains("carries a token"), "{error:?}");
        }
        let error = http::redirect(start, downgrade, &headers, Some(&allowed)).unwrap_err();
        assert!(error.message.contains("plain HTTP"), "{error:?}");
    }
    assert_eq!(
        http::redirect(start, changed_host, &[], Some(&allowed)).unwrap(),
        changed_host
    );
    let error = http::redirect(start, downgrade, &[], Some(&allowed)).unwrap_err();
    assert!(error.message.contains("plain HTTP"), "{error:?}");
    let error = http::redirect(
        start,
        "https://elsewhere.example.org/to",
        &[],
        Some(&allowed),
    )
    .unwrap_err();
    assert!(error.message.contains("allowed_hosts"), "{error:?}");
}

#[test]
fn interview_subjects_keep_real_invites_and_drop_marketing() {
    let cases = [
        (true, "Your interviews are scheduled"),
        (true, "Interviewing with us: schedule"),
        (true, "Interview invite"),
        (true, "Recruiter call"),
        (true, "Phone screen"),
        (true, "Technical screen"),
        (true, "On-site schedule"),
        (true, "Coding challenge"),
        (true, "Job offer"),
        (true, "Your offer letter"),
        (false, "Our best offer"),
        (false, "Product availability update"),
        (false, "Try Recruiter Lite free"),
        (false, "Next steps on your application"),
        (false, "Limited time offer"),
        (false, "New product availability"),
        (false, "Recruiter newsletter"),
        (false, "Next steps"),
        (false, "Your weekly digest"),
        (false, "Free trial"),
    ];
    let rows = cases
        .iter()
        .enumerate()
        .map(|(index, (_, subject))| mail::Message {
            id: index.to_string(),
            sender: String::new(),
            subject: (*subject).to_owned(),
            received: String::new(),
            account: "fixture".to_owned(),
        })
        .collect::<Vec<_>>();
    let groups = mail::classify(&rows);
    let expected = cases
        .iter()
        .zip(&rows)
        .filter(|((invite, _), _)| *invite)
        .map(|(_, row)| row.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(groups["interview"], serde_json::json!(expected));
}
