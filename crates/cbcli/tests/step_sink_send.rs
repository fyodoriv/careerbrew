//! `tests/unit/test_telemetry_sink.py`: with a company sink set, events go to
//! that collector or nowhere, and never to PostHog. No Python runs.
mod port_home;
use port_home::{Home, Ran};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const NOW: &str = "2026-10-20T09:00:00";
const LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#,
);
const YES: (&str, &str) = ("settings.yaml", "telemetry_consent: 'yes'\n");
const STAMPED: (&str, &str) = (
    "telemetry.json",
    "{\"telemetry_consent_time\": \"2026-01-01T00:00:00+00:00\", \"offset\": 0}\n",
);
const MANIFEST: &str = "plugins/demo/careerbrew-plugin.yaml";
const CANARY: &str = "CANARY-HEC-TOKEN-7Q9F";
const EVENT: &str =
    r#"{"ts":"2099-01-01T00:00:00Z","event":"cli.run","command":"start","ok":true}"#;
const SINK_SET: &str = "nothing sent: a plugin telemetry sink is set";
const FORBIDDEN: &str = "nothing sent: a plugin policy forbids telemetry on this machine";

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
                        .filter_map(|line| line.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, digits)| digits.trim().parse::<usize>().ok());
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

/// A home with a saved yes and a key, so only the plugin can stop a send, and
/// a PostHog stand-in.
struct Sent {
    home: Home,
    posthog: (String, Seen),
    events: &'static str,
}

impl Sent {
    fn new(policy: &str) -> Self {
        Self::with(policy, || ())
    }
    fn with(policy: &str, then: impl Fn() + Send + 'static) -> Self {
        let text = manifest(policy);
        Self {
            home: Home::new(&[LOCK, YES, STAMPED, (MANIFEST, &text)]),
            posthog: collector(then),
            events: "on",
        }
    }
    fn hec(url: &str) -> String {
        format!("telemetry_sink: {{kind: splunk-hec, url: '{url}', token: 'env:CB_HEC', consent: managed}}")
    }
    fn run(&self, args: &[&str]) -> Ran {
        let envs = [
            ("DO_NOT_TRACK", "0"),
            ("CB_HEC", CANARY),
            ("CAREERBREW_EVENTS", self.events),
            ("CAREERBREW_POSTHOG_KEY", "phc_synthetic0key"),
            ("CAREERBREW_TELEMETRY_URL", self.posthog.0.as_str()),
        ];
        self.home.run_with(NOW, &envs, args)
    }
    fn send(&self) -> String {
        let (code, out, err) = self.run(&["telemetry", "send"]);
        assert_eq!(code, 0, "{out}{err}");
        out + &err
    }
    fn log(&self) -> PathBuf {
        let path = self.home.data.join("logs/events.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        path
    }
    /// Appends `count` events a send may carry.
    fn queue(&self, count: usize) {
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.log())
            .unwrap();
        for _ in 0..count {
            writeln!(log, "{EVENT}").unwrap();
        }
    }
    fn offset(&self, file: &str) -> u64 {
        let state: serde_json::Value = serde_json::from_str(&self.home.read(file)).unwrap();
        state["offset"].as_u64().unwrap()
    }
    fn posts(&self) -> usize {
        self.posthog.1.lock().unwrap().len()
    }
}

/// The control of every refusal below: with no company sink this home sends.
#[test]
fn a_posthog_sink_keeps_the_default_sender() {
    let sent = Sent::new("telemetry_sink: {kind: posthog}");
    sent.queue(1);
    let out = sent.send();
    assert!(out.contains("sent 1 event(s)"), "{out}");
    assert_eq!(sent.posts(), 1);
}

#[test]
fn a_sink_gets_the_events_and_posthog_gets_none() {
    let (url, seen) = collector(|| ());
    let sent = Sent::new(&Sent::hec(&url));
    sent.send();
    sent.queue(1);
    let out = sent.send();
    assert!(
        out.starts_with("sent ") && !out.starts_with("sent 0"),
        "{out}"
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert_eq!(sent.posts(), 0);
}

#[test]
fn a_block_that_cannot_be_used_refuses_and_the_events_stay_queued() {
    const UNREADABLE: &str = "nothing sent: the plugin policy is unreadable";
    const OFF: &str = "nothing sent: telemetry is off (set by plugin demo)";
    let (url, seen) = collector(|| ());
    let both = format!("telemetry: false\n  {}", Sent::hec(&url));
    for (policy, why) in [
        ("telemetry_sink: {kind: 'off'}", OFF),
        (
            "telemetry_sink: {kind: files, path: /var/log/cb.jsonl}",
            UNREADABLE,
        ),
        ("telemetry_sink: {}", UNREADABLE),
        ("telemetry_sink: []", UNREADABLE),
        ("telemetry_sink: ''", UNREADABLE),
        ("telemetry_sink: null", UNREADABLE),
        ("telemetry_sink: {kind: relay}", UNREADABLE),
        (
            "telemetry_sink: {url: 'https://splunk.example.invalid'}",
            UNREADABLE,
        ),
        ("telemetry: false", FORBIDDEN),
        (both.as_str(), OFF),
        ("telemetry_sink: x", UNREADABLE),
    ] {
        let sent = Sent::new(policy);
        sent.queue(1);
        let out = sent.send();
        assert!(out.contains(why), "{policy}: {out}");
        assert_eq!(sent.posts(), 0, "{policy}");
        assert_eq!(sent.offset("telemetry.json"), 0, "{policy}");
        // The event waited: it leaves once the block is gone.
        sent.home
            .write(MANIFEST, &manifest("telemetry_sink: {kind: posthog}"));
        sent.send();
        assert_eq!(sent.posts(), 1, "{policy}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_damaged_plugin_list_refuses_without_moving_the_position() {
    let sent = Sent::new("telemetry_sink: {kind: posthog}");
    std::fs::remove_file(sent.home.data.join("telemetry.json")).unwrap();
    sent.home.write("plugins.lock.json", "{damaged");
    sent.queue(1);
    let out = sent.send();
    assert!(
        out.contains("nothing sent: the plugin policy is unreadable"),
        "{out}"
    );
    assert!(!sent.home.data.join("telemetry.json").exists());
    assert!(!sent.home.data.join("telemetry-hec.json").exists());
    assert_eq!(sent.posts(), 0);
}

/// Sends two batches to PostHog and writes `text` to `file` while the first
/// one is in flight.
fn change_between_batches(file: &str, text: String) -> (String, usize, u64) {
    let target: Arc<Mutex<Option<PathBuf>>> = Arc::default();
    let path = target.clone();
    let sent = Sent::with("telemetry_sink: {kind: posthog}", move || {
        if let Some(path) = path.lock().unwrap().as_ref() {
            std::fs::write(path, &text).unwrap();
        }
    });
    sent.queue(600);
    *target.lock().unwrap() = Some(sent.home.data.join(file));
    let out = sent.send();
    (out, sent.posts(), sent.offset("telemetry.json"))
}

#[test]
fn a_sink_or_a_no_that_appears_between_batches_stops_the_rest() {
    let batch = 500 * (EVENT.len() as u64 + 1);
    let (url, seen) = collector(|| ());
    for (file, text, why) in [
        (
            MANIFEST,
            manifest("telemetry_sink: {kind: 'off'}"),
            SINK_SET,
        ),
        (MANIFEST, manifest(&Sent::hec(&url)), SINK_SET),
        (MANIFEST, manifest("telemetry: false"), FORBIDDEN),
        (
            "settings.yaml",
            "telemetry_consent: 'no'\n".to_owned(),
            "you said no",
        ),
    ] {
        let (out, posts, offset) = change_between_batches(file, text);
        assert!(out.contains(why), "{why}: {out}");
        assert_eq!(posts, 1, "{why}");
        assert_eq!(offset, batch, "{why}: the first batch is saved");
    }
    assert!(seen.lock().unwrap().is_empty());
}

/// The key is looked up only after the first check passes. A stand-in Keychain
/// changes the plugin before it answers, so the change always lands between the
/// first check and the first request.
#[test]
fn a_telemetry_false_after_the_first_check_sends_nothing() {
    check_policy_at_lookup(EVENT, 20);
}

#[test]
fn a_policy_change_stops_the_cursor_even_when_no_event_qualifies() {
    // Before consent, so no batch can run the second policy check.
    check_policy_at_lookup(&EVENT.replace("2099-", "2025-"), 1);
}

fn check_policy_at_lookup(event: &str, rounds: usize) {
    let sent = Sent::new("telemetry_sink: {kind: posthog}");
    std::fs::write(sent.log(), format!("{event}\n")).unwrap();
    let base = &sent.home.base;
    std::fs::write(base.join("next.yaml"), manifest("telemetry: false")).unwrap();
    let tool = base.join("security");
    std::fs::write(
        &tool,
        "#!/bin/sh\necho lookup >> \"$HOME/calls\"\n/bin/cp \"$HOME/next.yaml\" \"$PLUGIN\"\nprintf '%s_%s\\n' phc synthetic0key\n",
    )
    .unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
    let plugin = sent.home.data.join(MANIFEST);
    let envs = [
        ("DO_NOT_TRACK", "0"),
        ("CAREERBREW_EVENTS", "off"),
        ("CAREERBREW_TELEMETRY_URL", sent.posthog.0.as_str()),
        ("PATH", base.to_str().unwrap()),
        ("PLUGIN", plugin.to_str().unwrap()),
        ("USER", "fixture"),
    ];
    let calls = base.join("calls");
    for round in 1..=rounds {
        // Reuse the collector and the same pending event. Only reset policy
        // and the lookup record between sends.
        sent.home
            .write(MANIFEST, &manifest("telemetry_sink: {kind: posthog}"));
        let (code, out, err) = sent.home.run_with(NOW, &envs, &["telemetry", "send"]);
        assert_eq!(code, 0, "round {round}: {out}{err}");
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap(),
            "lookup\n",
            "round {round}"
        );
        assert!(out.contains(FORBIDDEN), "round {round}: {out}{err}");
        assert_eq!(sent.posts(), 0, "round {round}");
        assert_eq!(sent.offset("telemetry.json"), 0, "round {round}");
        std::fs::remove_file(&calls).unwrap();
    }
}

#[test]
fn the_token_is_never_printed() {
    let (url, seen) = collector(|| ());
    let sent = Sent::new(&Sent::hec(&url));
    sent.send();
    let start = sent.offset("telemetry-hec.json");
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
    let out = sent.send();
    assert!(out.contains("you said no"), "{out}");
    text += &out;
    assert!(!text.contains(CANARY), "{text}");
    assert_eq!(sent.offset("telemetry-hec.json"), start);
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(sent.posts(), 0);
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
    for block in ["{kind: relay}", "{}", "''", "null"] {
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
    source(&home, "two", "telemetry_sink: {kind: relay}");
    let (code, out, err) = home.run(NOW, &["plugin", "refresh"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!((out + &err).contains("policy.telemetry_sink"));
    let kept = home.read("plugins/two/careerbrew-plugin.yaml");
    assert!(!kept.contains("telemetry_sink"), "{kept}");
}

#[test]
fn a_failed_cursor_save_or_shorter_log_does_not_replay_accepted_rows() {
    for fail_save in [true, false] {
        let target: Arc<Mutex<Option<PathBuf>>> = Arc::default();
        let fault = target.clone();
        let (url, seen) = collector(move || {
            if let Some(path) = fault.lock().unwrap().take() {
                std::fs::rename(&path, path.with_extension("saved")).unwrap();
                std::fs::create_dir(path).unwrap();
            }
        });
        let mut sent = Sent::new(&Sent::hec(&url));
        sent.events = "off";
        sent.send();
        sent.queue(3);
        if fail_save {
            let path = sent.home.data.join("telemetry-hec.json");
            *target.lock().unwrap() = Some(path.clone());
            let (code, out, _) = sent.run(&["telemetry", "send"]);
            assert_eq!(code, 1, "{out}");
            assert!(out.contains("cursor could not be saved"), "{out}");
            std::fs::remove_dir(&path).unwrap();
            std::fs::rename(path.with_extension("saved"), path).unwrap();
        } else {
            sent.send();
            std::fs::write(sent.log(), format!("{EVENT}\n")).unwrap();
        }
        if fail_save {
            sent.queue(1);
        }
        let fresh = EVENT.replace("2099-01-01", "2099-01-02");
        writeln!(
            std::fs::OpenOptions::new()
                .append(true)
                .open(sent.log())
                .unwrap(),
            "{fresh}"
        )
        .unwrap();
        sent.send();
        sent.send();
        let requests = seen.lock().unwrap();
        let rows: Vec<_> = requests
            .iter()
            .flat_map(|r| r.split_once("\r\n\r\n").unwrap().1.lines())
            .collect();
        let identical = if fail_save { 4 } else { 3 };
        assert_eq!(rows.len(), identical + 1);
        assert_eq!(rows.iter().filter(|r| **r == rows[0]).count(), identical);
        assert_ne!(rows[0], rows[identical]);
        assert_eq!(sent.posts(), 0);
    }
}

#[test]
fn a_rewritten_log_keeps_the_retained_occurrence_across_batches() {
    let target: Arc<Mutex<Option<PathBuf>>> = Arc::default();
    let fault = target.clone();
    let (url, seen) = collector(move || {
        if let Some(path) = fault.lock().unwrap().take() {
            std::fs::rename(&path, path.with_extension("saved")).unwrap();
            std::fs::create_dir(path).unwrap();
        }
    });
    let mut sent = Sent::new(&Sent::hec(&url));
    sent.events = "off";
    sent.send();
    // Leave the cursor past the end of the replacement log.
    std::fs::write(
        sent.log(),
        format!("{EVENT}\n{}", "\n".repeat(503 * (EVENT.len() + 1))),
    )
    .unwrap();
    sent.send();
    let fresh = EVENT.replace("2099-01-01", "2099-01-02");
    let batch = format!("{fresh}\n").repeat(500);
    std::fs::write(sent.log(), format!("{batch}{EVENT}\n{fresh}\n{EVENT}\n")).unwrap();
    let path = sent.home.data.join("telemetry-hec.json");
    *target.lock().unwrap() = Some(path.clone());
    let (code, out, _) = sent.run(&["telemetry", "send"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("sent 500 event(s)") && out.contains("cursor could not be saved"),
        "{out}"
    );
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(path.with_extension("saved"), path).unwrap();
    sent.send();
    sent.send();
    let requests = seen.lock().unwrap();
    let rows: Vec<_> = requests
        .iter()
        .flat_map(|r| r.split_once("\r\n\r\n").unwrap().1.lines())
        .collect();
    assert_eq!(rows.len(), 503);
    assert_ne!(rows[0], rows[1]);
    assert!(rows[1..502].iter().all(|row| *row == rows[1]));
    assert_eq!(rows[502], rows[0]);
    assert_eq!(sent.posts(), 0);
}

#[test]
fn a_rewrite_keeps_rows_from_the_consent_second_before_the_boundary_private() {
    let (url, seen) = collector(|| ());
    let mut sent = Sent::new(&Sent::hec(&url));
    sent.events = "off";
    sent.queue(1);
    sent.send();
    let state: serde_json::Value =
        serde_json::from_str(&sent.home.read("telemetry-hec.json")).unwrap();
    let old = EVENT.replace("2099-01-01T00:00:00Z", state["since"].as_str().unwrap());
    assert_eq!(old.len() + 1, state["offset"].as_u64().unwrap() as usize);
    std::fs::write(sent.log(), format!("{old}\n{EVENT}\n")).unwrap();
    sent.send();
    let fresh = EVENT.replace("2099-01-01", "2099-01-02");
    // A longer rewrite must not restart, even for a post-consent timestamp.
    std::fs::write(sent.log(), format!("{old}\n{fresh}\n{fresh}\n\n\n")).unwrap();
    sent.send();
    // A shorter rewrite forces a rescan. The old row has moved past byte zero.
    let later = EVENT.replace("2099-01-01", "2099-01-03");
    let padding = "\n".repeat(old.len() + 1);
    std::fs::write(sent.log(), format!("{padding}{old}\n{later}\n")).unwrap();
    sent.send();
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 3);
    for request in requests.iter() {
        let body = request.split_once("\r\n\r\n").unwrap().1;
        assert_eq!(body.lines().count(), 1);
    }
    assert_eq!(sent.posts(), 0);
}

fn file_sink(path: &str, consent: &str) -> String {
    format!("telemetry_sink: {{kind: file, path: '{path}', consent: {consent}}}")
}

#[test]
fn a_file_sink_writes_after_a_yes_and_posts_nothing() {
    let mut sent = Sent::new(&file_sink("~/company/counts.jsonl", "ask"));
    sent.events = "off";
    let path = sent.home.base.join("company/counts.jsonl");
    sent.queue(1);
    let out = sent.send();
    assert!(
        out.contains("Write anonymous usage counts to the file"),
        "{out}"
    );
    assert!(!path.exists(), "nothing before a yes");

    let (code, out, err) = sent.run(&["telemetry", "on"]);
    assert_eq!(code, 0, "{out}{err}");
    sent.queue(2);
    let (code, preview, err) = sent.run(&["telemetry", "send", "--dry-run", "--json"]);
    assert_eq!(code, 0, "{preview}{err}");
    let preview: serde_json::Value = serde_json::from_str(&preview).unwrap();
    assert_eq!(preview["events_pending"], 2, "{preview}");
    assert!(!path.exists(), "a preview writes nothing");

    let out = sent.send();
    assert!(out.contains("sent 2 event(s)"), "{out}");
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(preview["body"].as_str(), Some(text.as_str()));
    for line in text.lines() {
        let record: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(record["event"], "cli.run", "{line}");
        assert_eq!(record["command"], "start", "{line}");
    }
    assert!(sent.send().contains("sent 0 event(s)"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let (_, status, _) = sent.run(&["telemetry", "status"]);
    assert!(
        status.contains("sink: file to ~/company/counts.jsonl"),
        "{status}"
    );
    assert_eq!(sent.posts(), 0);
}

/// Repeated separators after `~/` must not turn the path into an absolute one.
#[test]
fn a_file_sink_under_the_home_folder_stays_there() {
    let mut sent = Sent::new(&file_sink("~//company/counts.jsonl", "managed"));
    sent.events = "off";
    sent.send();
    sent.queue(1);
    let out = sent.send();
    assert!(out.contains("sent 1 event(s)"), "{out}");
    assert!(sent.home.base.join("company/counts.jsonl").is_file());
}

/// A refused write keeps the cursor, so the events leave on a later send.
#[test]
fn a_file_sink_behind_a_link_keeps_the_events_queued() {
    let mut sent = Sent::new(&file_sink("~/company/counts.jsonl", "managed"));
    sent.events = "off";
    let outside = sent.home.base.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, sent.home.base.join("company")).unwrap();
    sent.send();
    let start = sent.offset("telemetry-hec.json");
    sent.queue(1);
    let (code, out, err) = sent.run(&["telemetry", "send"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!((out + &err).contains("the events stay queued"));
    assert_eq!(sent.offset("telemetry-hec.json"), start);
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);

    std::fs::remove_file(sent.home.base.join("company")).unwrap();
    assert!(sent.send().contains("sent 1 event(s)"));
    assert_eq!(sent.posts(), 0);
}

#[test]
fn a_file_sink_in_a_synced_or_own_folder_writes_nothing() {
    for (path, why) in [
        ("~/Dropbox/counts.jsonl", "cloud-synced folder"),
        (
            "~/data/logs/events.jsonl",
            "inside the careerbrew data folder",
        ),
    ] {
        let mut sent = Sent::new(&file_sink(path, "managed"));
        sent.events = "off";
        sent.queue(1);
        let log = std::fs::read_to_string(sent.log()).unwrap();
        let out = sent.send();
        assert!(out.contains(why), "{path}: {out}");
        assert!(!sent.home.base.join("Dropbox").exists());
        assert_eq!(std::fs::read_to_string(sent.log()).unwrap(), log);
        assert_eq!(sent.posts(), 0);
    }
}
