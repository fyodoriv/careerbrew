//! HEC wire format and collector responses.

use super::*;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc;

fn event(name: &str, ts: &str, command: &str) -> Value {
    json!({
        "event": name,
        "distinct_id": "install-1",
        "timestamp": ts,
        "properties": {
            "command": command,
            "status": "ok",
            "app_version": "1.2.3",
            "os": "darwin",
            "arch": "arm64",
            "runtime": "python",
            "$process_person_profile": false,
            "$geoip_disable": true,
        },
    })
}

fn hec() -> Hec {
    Hec {
        url: "https://splunk.example.com:8088/services/collector/event".into(),
        token: "env:CB_SINK_TEST_TOKEN".into(),
        index: None,
        sourcetype: None,
        consent: "ask".into(),
        plugin: "acme".into(),
    }
}

#[test]
fn hec_body_matches_the_documented_shape() {
    let events = vec![event("cli.run", "1970-01-02T00:00:00Z", "start")];
    let body = hec_body(&events, "deadbeef", &hec(), false);
    let records = body
        .split('\n')
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record["time"], json!(86400));
    assert_eq!(record["host"], json!("careerbrew"));
    assert_eq!(record["source"], json!("careerbrew"));
    assert_eq!(record["sourcetype"], json!("careerbrew:event"));
    assert!(
        record.get("index").is_none(),
        "index only when the plugin sets one"
    );
    let object = &record["event"];
    assert_eq!(object["event"], json!("cli.run"));
    assert_eq!(object["install_id"], json!("deadbeef"));
    assert_eq!(object["command"], json!("start"));
    assert!(object.get("$process_person_profile").is_none());
    assert!(object.get("$geoip_disable").is_none());
    // The objects join with newlines; the event keeps no PostHog envelope.
    assert!(!body.ends_with('\n'));
    assert!(body.contains("\"event\":{"));
}

#[test]
fn hec_body_sets_index_and_sourcetype_when_named() {
    let mut sink = hec();
    sink.index = Some("main".into());
    sink.sourcetype = Some("careerbrew:custom".into());
    let body = hec_body(
        &[event("cli.run", "1970-01-01T00:00:00Z", "start")],
        "id",
        &sink,
        false,
    );
    assert!(body.contains("\"index\":\"main\""), "{body}");
    assert!(
        body.contains("\"sourcetype\":\"careerbrew:custom\""),
        "{body}"
    );
}

#[test]
fn error_logs_flag_gates_the_web_control_error_class() {
    let mut web_error = event("web.act", "1970-01-01T00:00:00Z", "web.act");
    web_error["properties"]["status"] = json!("error");
    web_error["properties"]["error"] = json!("valueerror");
    let stripped = hec_body(&[web_error.clone()], "id", &hec(), false);
    assert!(!stripped.contains("valueerror"), "{stripped}");
    let kept = hec_body(&[web_error], "id", &hec(), true);
    assert!(kept.contains("valueerror"), "{kept}");
}

/// A local fake HEC collector records the request and sends the supplied answer.
fn fake_collector(
    status: &'static str,
    answer: &'static str,
    location: Option<String>,
) -> (String, mpsc::Receiver<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/services/collector/event",
        listener.local_addr().unwrap()
    );
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        // Read the head and the declared body: one read is not guaranteed to
        // carry the whole request (the hosted Linux runner splits the send).
        loop {
            let read = stream.read(&mut buffer).unwrap();
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read]);
            if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                let length = bytes[..end]
                    .windows(15)
                    .position(|w| w == b"Content-Length:")
                    .and_then(|at| {
                        let digits: String = bytes[at + 15..end]
                            .iter()
                            .skip_while(|b| !b.is_ascii_digit())
                            .take_while(|b| b.is_ascii_digit())
                            .map(|b| *b as char)
                            .collect();
                        digits.parse::<usize>().ok()
                    })
                    .unwrap_or(0);
                if bytes.len() >= end + 4 + length {
                    break;
                }
            }
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let redirect = location.map_or_else(String::new, |url| format!("Location: {url}\r\n"));
        write!(
            stream,
            "HTTP/1.1 {status}\r\n{redirect}Content-Length: {}\r\n\r\n{answer}",
            answer.len()
        )
        .unwrap();
        let _ = tx.send(text);
    });
    (url, rx)
}

/// One scratch data root for the whole module: `secret`'s backend check and
/// the cloud check read the plugin policy from `CAREERBREW_HOME`. Every test
/// sets the same value, so concurrent test threads cannot disagree.
fn home() -> &'static Path {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = HOME.get_or_init(|| tempfile::tempdir().unwrap());
    std::env::set_var("CAREERBREW_HOME", dir.path());
    dir.path()
}

#[test]
fn hec_delivery_checks_the_answer_and_keeps_remote_text_private() {
    home();
    std::env::set_var("CB_SINK_TEST_TOKEN", "canary-token-9f8e7d");
    let events = [event("cli.run", "1970-01-02T00:00:00Z", "start")];
    let redirect_target = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    redirect_target.set_nonblocking(true).unwrap();
    let location = format!("http://{}/target", redirect_target.local_addr().unwrap());
    for (status, answer, expected) in [
        ("200 OK", r#"{"code":0}"#, Ok(())),
        (
            "200 OK",
            r#"{"code":6,"text":"canary-token-9f8e7d"}"#,
            Err("HEC status 6".into()),
        ),
        ("200 OK", "", Err("invalid HEC response".into())),
        (
            "403 canary-token-9f8e7d",
            "canary-token-9f8e7d",
            Err("HTTP status 403".into()),
        ),
        ("302 Redirect", "", Err("HTTP status 302".into())),
    ] {
        let redirect = (status == "302 Redirect").then(|| location.clone());
        let (url, rx) = fake_collector(status, answer, redirect);
        let hec = Hec { url, ..hec() };
        let body = hec_body(&events, "install-9", &hec, false);
        let result = token(&hec).and_then(|token| deliver(&hec, &token, &body, Some(&[])));
        assert_eq!(
            redirect_target.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(result, expected);
        let request = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /services/collector/event HTTP/1.1\r\n"));
        assert!(request.contains("Authorization: Splunk canary-token-9f8e7d\r\n"));
        assert_eq!(request.split_once("\r\n\r\n").unwrap().1, body);
    }
    std::env::remove_var("CB_SINK_TEST_TOKEN");
}
