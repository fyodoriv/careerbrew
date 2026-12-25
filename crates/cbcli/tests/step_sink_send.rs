//! `tests/unit/test_telemetry_sink.py`: with a company sink set, events go to
//! that collector or nowhere, and never to PostHog. No Python runs.
mod port_home;
use port_home::{Home, Ran};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const NOW: &str = "2026-10-20T09:00:00";
const LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#,
);
const MANIFEST: &str = "plugins/demo/careerbrew-plugin.yaml";
const CANARY: &str = "CANARY-HEC-TOKEN-7Q9F";

fn manifest(policy: &str) -> String {
    format!("name: demo\nversion: '1'\npolicy:\n  {policy}\n")
}

type Seen = Arc<Mutex<Vec<String>>>;

/// A local collector. It keeps each request, runs `then`, and answers code 0.
fn collector(then: impl Fn() + Send + 'static) -> (String, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/services/collector/event",
        listener.local_addr().unwrap()
    );
    let seen: Seen = Arc::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let read = stream.read(&mut buffer).unwrap_or(0);
                bytes.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&bytes);
                let done = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("Content-Length:"))
                        .and_then(|digits| digits.trim().parse::<usize>().ok());
                    body.len() >= length.unwrap_or(0)
                });
                if read == 0 || done {
                    break;
                }
            }
            kept.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&bytes).into_owned());
            then();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{\"code\":0}");
        }
    });
    (url, seen)
}

/// A home whose plugin sends to `url`, and a PostHog stand-in that must stay
/// silent.
struct Sent {
    home: Home,
    posthog: (String, Seen),
}

impl Sent {
    fn new(policy: &str) -> Self {
        let text = manifest(policy);
        let home = Home::new(&[LOCK, (MANIFEST, &text)]);
        Self {
            home,
            posthog: collector(|| ()),
        }
    }
    fn hec(url: &str) -> String {
        format!("telemetry_sink: {{kind: splunk-hec, url: '{url}', token: 'env:CB_HEC', consent: managed}}")
    }
    fn run(&self, args: &[&str]) -> Ran {
        let envs = [
            ("DO_NOT_TRACK", "0"),
            ("CB_HEC", CANARY),
            ("CAREERBREW_POSTHOG_KEY", "phc_synthetic0key"),
            ("CAREERBREW_TELEMETRY_URL", self.posthog.0.as_str()),
        ];
        self.home.run_with(NOW, &envs, args)
    }
    /// Appends `count` events a send may carry.
    fn queue(&self, count: usize) {
        let line = r#"{"ts":"2099-01-01T00:00:00Z","event":"cli.run","command":"start","ok":true}"#;
        let path = self.home.data.join("logs/events.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        for _ in 0..count {
            writeln!(log, "{line}").unwrap();
        }
    }
    fn offset(&self) -> u64 {
        let state: serde_json::Value =
            serde_json::from_str(&self.home.read("telemetry-hec.json")).unwrap();
        state["offset"].as_u64().unwrap()
    }
    fn posthog_is_silent(&self) {
        assert!(self.posthog.1.lock().unwrap().is_empty());
    }
}

#[test]
fn a_sink_gets_the_events_and_posthog_gets_none() {
    let (url, seen) = collector(|| ());
    let sent = Sent::new(&Sent::hec(&url));
    let (code, out, err) = sent.run(&["telemetry", "send"]);
    assert_eq!(code, 0, "{out}{err}");
    sent.queue(1);
    let (code, out, err) = sent.run(&["telemetry", "send"]);
    assert!(
        out.starts_with("sent ") && !out.starts_with("sent 0"),
        "{code}: {out}{err}"
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
    sent.posthog_is_silent();
}

#[test]
fn a_posthog_sink_keeps_the_default_sender() {
    let sent = Sent::new("telemetry_sink: {kind: posthog}");
    let (code, out, err) = sent.run(&["telemetry", "send"]);
    assert!(
        out.contains("not answered yet"),
        "the default consent gate answers: {code}: {out}{err}"
    );
    assert!(!sent.home.data.join("telemetry-hec.json").exists());
    sent.posthog_is_silent();
}

#[test]
fn a_block_that_cannot_be_used_sends_nothing_anywhere() {
    for policy in [
        "telemetry_sink: {kind: 'off'}",
        "telemetry_sink: {kind: file, path: /var/log/cb.jsonl}",
        "telemetry_sink: {}",
        "telemetry_sink: []",
        "telemetry_sink: ''",
        "telemetry_sink: null",
        "telemetry_sink: {kind: relay}",
        "telemetry_sink: {url: 'https://splunk.example.invalid'}",
        "telemetry: false",
    ] {
        let sent = Sent::new(policy);
        sent.queue(1);
        let (code, out, err) = sent.run(&["telemetry", "send"]);
        assert_ne!(code, 64, "{policy}: handed over: {out}{err}");
        assert!(!out.contains("sent 1"), "{policy}: {out}");
        sent.posthog_is_silent();
    }
}

#[test]
fn a_damaged_plugin_list_refuses_without_moving_the_position() {
    let sent = Sent::new("telemetry_sink: {kind: posthog}");
    sent.home
        .write("settings.yaml", "telemetry_consent: 'yes'\n");
    sent.home.write("plugins.lock.json", "{damaged");
    sent.queue(1);
    let (_, out, err) = sent.run(&["telemetry", "send"]);
    assert!(out.contains("Telemetry is off."), "{out}{err}");
    assert_eq!(
        sent.home.read("settings.yaml"),
        "telemetry_consent: 'yes'\n"
    );
    assert!(!sent.home.data.join("telemetry.json").exists());
    assert!(!sent.home.data.join("telemetry-hec.json").exists());
    sent.posthog_is_silent();
}

/// Sends two batches and changes `file` while the first one is in flight.
fn change_between_batches(file: &'static str, text: String) -> (String, usize, u64, u64) {
    let target: Arc<Mutex<Option<PathBuf>>> = Arc::default();
    let path = target.clone();
    let (url, seen) = collector(move || {
        if let Some(path) = path.lock().unwrap().as_ref() {
            std::fs::write(path, &text).unwrap();
        }
    });
    let sent = Sent::new(&Sent::hec(&url));
    sent.run(&["telemetry", "send"]);
    let start = sent.offset();
    sent.queue(600);
    *target.lock().unwrap() = Some(sent.home.data.join(file));
    let (_, out, _) = sent.run(&["telemetry", "send"]);
    sent.posthog_is_silent();
    let requests = seen.lock().unwrap().len();
    (out, requests, start, sent.offset())
}

#[test]
fn a_sink_turned_off_between_batches_stops_the_rest() {
    for policy in ["telemetry_sink: {kind: 'off'}", "telemetry: false"] {
        let (out, requests, start, end) = change_between_batches(MANIFEST, manifest(policy));
        assert!(out.contains("sent 500 event(s)"), "{out}");
        // `off` names the plugin; `telemetry: false` leaves no company sink.
        assert!(out.contains("stopped: "), "{out}");
        assert_eq!(requests, 1);
        assert!(end > start, "the first batch is saved");
    }
}

#[test]
fn a_no_between_batches_stops_the_rest() {
    let (out, requests, start, end) =
        change_between_batches("settings.yaml", "telemetry_consent: 'no'\n".to_owned());
    assert!(out.contains("sent 500 event(s)"), "{out}");
    assert!(out.contains("you said no"), "{out}");
    assert_eq!(requests, 1);
    assert!(end > start, "the first batch is saved");
}

#[test]
fn the_token_is_never_printed_and_a_refused_event_stays_queued() {
    let (url, seen) = collector(|| ());
    let sent = Sent::new(&Sent::hec(&url));
    sent.run(&["telemetry", "send"]);
    let start = sent.offset();
    sent.queue(1);
    let mut text = String::new();
    for args in [
        &["telemetry", "status"][..],
        &["telemetry", "send", "--dry-run"],
    ] {
        let (_, out, err) = sent.run(args);
        text += &(out + &err);
    }
    sent.home
        .write("settings.yaml", "telemetry_consent: 'no'\n");
    let (_, out, err) = sent.run(&["telemetry", "send"]);
    assert!(out.contains("you said no"), "{out}{err}");
    text += &(out + &err);
    assert!(!text.contains(CANARY), "{text}");
    assert_eq!(sent.offset(), start);
    assert!(seen.lock().unwrap().is_empty());
}

/// Writes a plugin source folder and returns its path.
fn source(home: &Home, name: &str, policy: &str) -> String {
    let folder = home.base.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let text =
        format!("name: {name}\nversion: '1'\ndescription: Synthetic.\npolicy:\n  {policy}\n");
    std::fs::write(folder.join("careerbrew-plugin.yaml"), text).unwrap();
    folder.to_str().unwrap().to_owned()
}

#[test]
fn an_unusable_sink_is_refused_before_a_file_lands() {
    let home = Home::new(&[]);
    for block in ["{kind: file, path: /var/log/cb.jsonl}", "{}", "''", "null"] {
        let path = source(&home, "acme", &format!("telemetry_sink: {block}"));
        let (code, out, err) = home.run(NOW, &["plugin", "add", &path]);
        assert_eq!(code, 2, "{block}: {out}{err}");
        assert!((out + &err).contains("policy.telemetry_sink"), "{block}");
        assert!(!home.data.join("plugins/acme").exists(), "{block}");
    }
    let path = source(&home, "acme", "allowed_routes: [local]");
    home.ok(NOW, &["plugin", "add", &path]);
    assert!(home.data.join("plugins/acme").exists());
}

#[test]
fn a_refresh_keeps_the_copy_of_a_source_that_gained_an_unusable_sink() {
    let home = Home::new(&[]);
    for name in ["one", "two"] {
        let path = source(&home, name, "allowed_routes: [local]");
        home.ok(NOW, &["plugin", "add", &path]);
    }
    source(&home, "two", "telemetry_sink: {kind: file, path: /x}");
    let (code, out, err) = home.run(NOW, &["plugin", "refresh"]);
    assert_eq!(code, 2, "{out}{err}");
    let kept = home.read("plugins/two/careerbrew-plugin.yaml");
    assert!(!kept.contains("telemetry_sink"), "{kept}");
}
