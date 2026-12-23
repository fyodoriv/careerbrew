//! `sink` unit tests (issue #282): the exact HEC body, the file sink's
//! mode/rotation/symlink/cloud refusals, the merged-policy decision, and one
//! local fake collector that records the request bytes. No test sends
//! anything off the machine.

use super::*;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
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
fn file_body_writes_one_json_object_per_line() {
    let events = vec![
        event("cli.run", "1970-01-01T00:00:00Z", "start"),
        event("cards.review", "1970-01-01T00:00:01Z", "cards.review"),
    ];
    let body = file_body(&events, "id", false);
    let lines = body.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 2);
    for line in lines {
        let parsed: Value = serde_json::from_str(line).unwrap();
        assert_eq!(parsed["install_id"], json!("id"));
    }
    assert!(body.ends_with('\n'));
}

#[test]
fn error_logs_flag_gates_the_web_control_error_class() {
    let mut web_error = event("web.act", "1970-01-01T00:00:00Z", "web.act");
    web_error["properties"]["status"] = json!("error");
    web_error["properties"]["error"] = json!("valueerror");
    let stripped = file_body(&[web_error.clone()], "id", false);
    assert!(!stripped.contains("valueerror"), "{stripped}");
    let kept = file_body(&[web_error], "id", true);
    assert!(kept.contains("valueerror"), "{kept}");
}

#[test]
fn sink_decision_reads_the_merged_policy() {
    assert_eq!(Sink::from_policy(&json!({})), Sink::Posthog);
    assert_eq!(
        Sink::from_policy(&json!({"telemetry_sink": {"kind": "off", "plugin": "acme"}})),
        Sink::Off {
            plugin: "acme".into()
        }
    );
    let policy = json!({"telemetry_sink": {"kind": "file", "path": "/var/log/cb.jsonl", "consent": "managed", "plugin": "acme"}});
    let sink = Sink::from_policy(&policy);
    assert_eq!(sink.kind(), "file");
    assert!(sink.managed());
    assert_eq!(sink.destination(), "/var/log/cb.jsonl");
    assert_eq!(sink.plugin(), "acme");
}

#[test]
fn deliver_refuses_every_state_but_the_plugin_sinks() {
    let events = [event("cli.run", "1970-01-01T00:00:00Z", "start")];
    let err = deliver(&events, &json!({}), "id", std::time::Duration::from_secs(1)).unwrap_err();
    assert_eq!(err.class, "refused");
    let err = deliver(
        &events,
        &json!({"telemetry_sink": {"kind": "off", "plugin": "acme"}}),
        "id",
        std::time::Duration::from_secs(1),
    )
    .unwrap_err();
    assert!(err.message.contains("acme"), "{err:?}");
    let err = deliver(
        &events,
        &json!({"telemetry_sink": {"kind": "conflict", "plugins": ["acme", "beta"], "why": "plugins acme and beta set different telemetry sinks; refuse both"}}),
        "id",
        std::time::Duration::from_secs(1),
    )
    .unwrap_err();
    assert!(err.message.contains("refuse both"), "{err:?}");
}

fn no_cloud(_: &Path) -> String {
    String::new()
}

#[test]
fn file_sink_creates_with_mode_600_and_appends() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sink.jsonl");
    let line = b"{\"install_id\":\"id\"}\n";
    append_file(&path, line, &no_cloud).unwrap();
    let meta = std::fs::metadata(&path).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    append_file(&path, line, &no_cloud).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 2);
}

#[test]
fn file_sink_rotates_past_the_threshold() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sink.jsonl");
    std::fs::write(&path, vec![b'x'; 16]).unwrap();
    let body = vec![b'y'; 8];
    append_file_with_rotate(&path, &body, &no_cloud, 20).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), body);
    assert_eq!(
        std::fs::read(dir.path().join("sink.jsonl.1")).unwrap(),
        vec![b'x'; 16]
    );
}

#[test]
fn file_sink_refuses_symlinked_file_parent_and_rotation_target() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    // A symlinked file.
    let target = dir.path().join("target.jsonl");
    std::fs::write(&target, b"{}").unwrap();
    let link = dir.path().join("link.jsonl");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let err = append_file(&link, b"{}\n", &no_cloud).unwrap_err();
    assert!(err.message.contains("symlinked"), "{err:?}");
    // A symlinked parent folder.
    let parent_link = dir.path().join("parent-link");
    std::os::unix::fs::symlink(&real, &parent_link).unwrap();
    let err = append_file(&parent_link.join("sink.jsonl"), b"{}\n", &no_cloud).unwrap_err();
    assert!(err.message.contains("symlinked"), "{err:?}");
    // A symlinked rotation target.
    let rotating = dir.path().join("rotating.jsonl");
    std::fs::write(&rotating, vec![b'x'; 16]).unwrap();
    let rotated_link = dir.path().join("rotating.jsonl.1");
    std::os::unix::fs::symlink(&target, &rotated_link).unwrap();
    let err = append_file_with_rotate(&rotating, &[b'y'; 8], &no_cloud, 20).unwrap_err();
    assert!(err.message.contains("rotation target"), "{err:?}");
}

#[test]
fn file_sink_refuses_a_cloud_synced_folder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sink.jsonl");
    let cloud = |_: &Path| "Dropbox".to_owned();
    let err = append_file(&path, b"{}\n", &cloud).unwrap_err();
    assert!(err.message.contains("cloud-synced"), "{err:?}");
}

/// A local fake HEC collector: records the request head and body, answers 200.
fn fake_collector() -> (String, mpsc::Receiver<String>) {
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
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        tx.send(text).unwrap();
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
fn hec_delivery_posts_the_exact_body_and_header() {
    home();
    std::env::set_var("CB_SINK_TEST_TOKEN", "canary-token-9f8e7d");
    let (url, rx) = fake_collector();
    let policy = json!({
        "telemetry_sink": {
            "kind": "splunk-hec",
            "url": url,
            "token": "env:CB_SINK_TEST_TOKEN",
            "index": "main",
            "consent": "managed",
            "plugin": "acme",
            "error_logs": false,
        }
    });
    let events = vec![event("cli.run", "1970-01-02T00:00:00Z", "start")];
    let sent = deliver(
        &events,
        &policy,
        "install-9",
        std::time::Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(sent, 1);
    let request = rx.recv().unwrap();
    assert!(
        request.starts_with("POST /services/collector/event HTTP/1.1\r\n"),
        "{request}"
    );
    assert!(
        request.contains("Authorization: Splunk canary-token-9f8e7d\r\n"),
        "{request}"
    );
    let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
    let record: Value = serde_json::from_str(body).unwrap();
    assert_eq!(record["host"], json!("careerbrew"));
    assert_eq!(record["sourcetype"], json!("careerbrew:event"));
    assert_eq!(record["index"], json!("main"));
    assert_eq!(record["event"]["install_id"], json!("install-9"));
    std::env::remove_var("CB_SINK_TEST_TOKEN");
}

#[test]
fn hec_delivery_failure_names_no_token() {
    home();
    std::env::set_var("CB_SINK_TEST_TOKEN", "canary-token-9f8e7d");
    let policy = json!({
        "telemetry_sink": {
            "kind": "splunk-hec",
            "url": "http://127.0.0.1:9/services/collector/event",
            "token": "env:CB_SINK_TEST_TOKEN",
            "plugin": "acme",
        }
    });
    let events = vec![event("cli.run", "1970-01-02T00:00:00Z", "start")];
    let err = deliver(&events, &policy, "id", std::time::Duration::from_secs(2)).unwrap_err();
    assert!(!err.message.contains("canary-token-9f8e7d"), "{err:?}");
    std::env::remove_var("CB_SINK_TEST_TOKEN");
}

#[test]
fn file_delivery_appends_the_events() {
    home();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sink.jsonl");
    let policy = json!({
        "telemetry_sink": {"kind": "file", "path": path, "consent": "ask", "plugin": "acme"}
    });
    let events = vec![event("cli.run", "1970-01-02T00:00:00Z", "start")];
    let sent = deliver(
        &events,
        &policy,
        "install-9",
        std::time::Duration::from_secs(1),
    )
    .unwrap();
    assert_eq!(sent, 1);
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.contains("\"install_id\":\"install-9\""),
        "{written}"
    );
}
