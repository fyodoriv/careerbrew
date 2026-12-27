//! Test the sent text and receipt through the native learner and data CLI.
mod port_home;

use careerbrew_day::{pm_learn, promises::ProsePromises};
use port_home::Home;
use serde_json::{json, Value};
use std::{fs, sync::Mutex};

const DAY: &str = "2026-10-21";
const NOW: &str = "2026-10-21T18:00:00+00:00";
const ID: &str = "slack:C0PM:1792618200.000001";
const OTHER_ID: &str = "slack:C0PM:1792618201.000001";
const DRAFT: &str = "billing: shipped export.\ntooling: fixed CI.";
const SENT: &str = "billing: shipped export. In draft";
const EDIT: &str = "billing: shipped export. In draft; shared the runbook.";
const MANUAL: &str = "billing: owner chose a separate final update.";
static ENV: Mutex<()> = Mutex::new(());

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

fn event(id: &str, actor: &str) -> Value {
    json!({"id":id,"source":"slack","actor":actor,"channel":"team-updates","kind":"message",
        "origin":"user","title":"Synthetic own message","at":"2026-10-21T17:30:00Z"})
}

#[test]
fn a_receipt_binds_only_its_edit_and_a_manual_record_replaces_it() {
    let _guard = ENV.lock().unwrap();
    let home = Home::new(&[(
        "settings.yaml",
        "timezone: Etc/UTC\npm_slack: '#team-updates'\n",
    )]);
    let root = &home.data;
    fs::remove_file(root.join(".plaintext")).unwrap();
    drop(home.front(NOW));
    std::env::set_var("CAREERBREW_EVENTS", "on");
    let key = careerbrew_vault::synthetic::key_for_data(root, &home.base.join("backup.key"), true)
        .unwrap();
    let receipt = pm_learn::Receipt {
        channel: "C0PM",
        ts: "1792618200.000001",
    };
    pm_learn::remember(root, DAY, DRAFT, DRAFT).unwrap();
    let path = pm_learn::receipt_relative(DAY);
    let read = || pm_learn::pm_sent_text(root, DAY).unwrap().unwrap();
    pm_learn::save_sent(root, DAY, SENT, Some(&receipt), &ProsePromises).unwrap();
    let raw = fs::read(root.join(&path)).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    for private in [receipt.channel, receipt.ts, SENT] {
        assert!(!String::from_utf8_lossy(&raw).contains(private));
    }
    assert_eq!(
        serde_json::from_slice::<Value>(&careerbrew_vault::open(Some(&key), &raw).unwrap())
            .unwrap(),
        json!({"id":ID}),
    );
    let (code, out, err) = home.run(NOW, &["data", "show", &path]);
    assert_eq!(code, 3, "{out}{err}");
    for private in [receipt.channel, receipt.ts, SENT] {
        assert!(!out.contains(private) && !err.contains(private));
    }

    home.write(
        "work/feed/events.jsonl",
        &jsonl(&[event(ID, "me"), event(OTHER_ID, "me")]),
    );
    home.write(
        "work/feed/originals.jsonl",
        &jsonl(&[json!({"id":OTHER_ID,"text":EDIT})]),
    );
    assert_eq!(read(), SENT);

    let matching = jsonl(&[json!({"id":ID,"text":EDIT})]);
    home.write("work/feed/originals.jsonl", &matching);
    assert_eq!(read(), EDIT);
    assert!(pm_learn::learn_sent(root, DAY, &ProsePromises).unwrap());
    let opened = |name: &str| {
        let bytes = fs::read(root.join(name)).unwrap();
        String::from_utf8(careerbrew_vault::open(Some(&key), &bytes).unwrap()).unwrap()
    };
    assert_eq!(opened(&pm_learn::sent_relative(DAY)).trim(), EDIT);
    let history: Value = serde_json::from_str(&opened(pm_learn::HISTORY)).unwrap();
    assert_eq!(history["day"], DAY);
    assert_eq!(history["body"], EDIT);
    home.write("work/feed/originals.jsonl", "");
    assert_eq!(
        read(),
        EDIT,
        "the saved fallback must keep the reconciled edit"
    );
    home.write("work/feed/originals.jsonl", &matching);
    pm_learn::save_sent(root, DAY, MANUAL, None, &ProsePromises).unwrap();
    assert!(!root.join(&path).exists());
    assert_eq!(read(), MANUAL);
    let sent_path = root.join(pm_learn::sent_relative(DAY));
    let saved = fs::read(&sent_path).unwrap();

    home.write(
        "work/feed/events.jsonl",
        &jsonl(&[event("untrusted-id", "me")]),
    );
    home.write(
        "work/feed/originals.jsonl",
        &jsonl(&[json!({"id":"untrusted-id","text":EDIT})]),
    );
    let log = root.join("logs/events.jsonl");
    for invalid in [
        json!(["not-a-receipt"]),
        json!("not-a-receipt"),
        json!({"id":17}),
        json!({"id":[ID]}),
        json!({"id":"untrusted-id"}),
    ] {
        let bytes = careerbrew_vault::seal(&key, invalid.to_string().as_bytes()).unwrap();
        fs::write(root.join(&path), &bytes).unwrap();
        let before = fs::read_to_string(&log).unwrap();
        assert_eq!(read(), MANUAL, "{invalid}");
        let after = fs::read_to_string(&log).unwrap();
        let events = after.strip_prefix(&before).unwrap();
        let rows: Vec<Value> = events
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 1, "{invalid}: {events}");
        assert_eq!(rows[0]["event"], "day.source.error", "{invalid}");
        assert_eq!(rows[0]["source_kind"], "pm-receipt", "{invalid}");
        assert_eq!(rows[0]["error"], "invalidreceipt", "{invalid}");
        assert_eq!(rows[0]["story"], "us-59", "{invalid}");
        pm_learn::learn_sent(root, DAY, &ProsePromises).unwrap();
        assert_eq!(fs::read(root.join(&path)).unwrap(), bytes);
        assert!(
            fs::read(&sent_path).unwrap() == saved,
            "{invalid}: rewrote the sealed sent file"
        );
    }
}

#[test]
fn a_pm_direct_message_needs_exact_retained_recipient_metadata() {
    let _guard = ENV.lock().unwrap();
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\npm_slack: U0ALEX\n")]);
    drop(home.front(NOW));
    pm_learn::remember(&home.data, DAY, DRAFT, DRAFT).unwrap();
    for (actor, channel, matched) in [
        (
            "me",
            json!({"id":"D0ALEX","name":"U0ALEX","is_im":true}),
            true,
        ),
        (
            "me",
            json!({"id":"D0PAT","name":"U0PAT","is_im":true}),
            false,
        ),
        (
            "other",
            json!({"id":"D0ALEX","name":"U0ALEX","is_im":true}),
            false,
        ),
        (
            "me",
            json!({"id":"G0TEAM","name":"U0ALEX","is_im":true,"is_mpim":true}),
            false,
        ),
        ("me", json!({"id":"D0ALEX","is_im":true}), false),
        (
            "me",
            json!({"id":"D0ALEX","name":"U0ALEX","is_im":"false"}),
            false,
        ),
        (
            "me",
            json!({"id":"D0ALEX","name":"U0ALEX","is_im":1}),
            false,
        ),
        (
            "me",
            json!({"id":"D0ALEX","name":"U0ALEX","is_im":true,"is_mpim":"false"}),
            false,
        ),
        (
            "me",
            json!({"id":"D0ALEX","name":"U0ALEX","is_im":true,"is_mpim":""}),
            false,
        ),
    ] {
        home.write("work/feed/events.jsonl", &jsonl(&[event(ID, actor)]));
        home.write(
            "work/feed/originals.jsonl",
            &jsonl(&[json!({"id":ID,"text":SENT,"original":{"channel":channel}})]),
        );
        assert_eq!(
            pm_learn::pm_sent_text(&home.data, DAY).unwrap().as_deref(),
            matched.then_some(SENT),
            "{actor}: {channel}",
        );
    }
}

#[test]
fn edits_of_one_sent_day_do_not_count_as_two_days() {
    let _guard = ENV.lock().unwrap();
    let home = Home::new(&[]);
    drop(home.front(NOW));
    let other = "2026-10-20";
    for day in [DAY, other] {
        pm_learn::remember(&home.data, day, DRAFT, DRAFT).unwrap();
    }
    pm_learn::save_sent(&home.data, DAY, DRAFT, None, &ProsePromises).unwrap();
    let history = home.data.join(pm_learn::HISTORY);
    pm_learn::learn_sent(&home.data, DAY, &ProsePromises).unwrap();
    let before = fs::metadata(&history)
        .ok()
        .map(|file| file.modified().unwrap());
    pm_learn::learn_sent(&home.data, DAY, &ProsePromises).unwrap();
    let after = fs::metadata(&history)
        .ok()
        .map(|file| file.modified().unwrap());
    assert_eq!(after, before);
    assert!(!history.exists());
    for body in [SENT, EDIT] {
        pm_learn::save_sent(&home.data, DAY, body, None, &ProsePromises).unwrap();
        assert!(pm_learn::learn_sent(&home.data, DAY, &ProsePromises).unwrap());
        assert_eq!(pm_learn::rules(&home.data, None).unwrap()["cut"], json!([]));
    }
    pm_learn::save_sent(&home.data, other, SENT, None, &ProsePromises).unwrap();
    assert!(pm_learn::learn_sent(&home.data, other, &ProsePromises).unwrap());
    assert_eq!(
        pm_learn::rules(&home.data, None).unwrap()["cut"],
        json!(["tooling"])
    );
}

#[test]
fn readers_and_learners_wait_for_the_complete_sent_pair() {
    use careerbrew_day::promises::PromiseRecorder;
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::Duration;

    struct PauseWriter(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl PromiseRecorder for PauseWriter {
        fn record(
            &self,
            root: &Path,
            day: &str,
            text: &str,
            revision: &str,
        ) -> careerbrew_day::Result<()> {
            self.0.send(()).unwrap();
            self.1.recv_timeout(Duration::from_secs(5)).unwrap();
            ProsePromises.record(root, day, text, revision)
        }
    }

    let _guard = ENV.lock().unwrap();
    let home = Home::new(&[(
        "settings.yaml",
        "timezone: Etc/UTC\npm_slack: '#team-updates'\n",
    )]);
    drop(home.front(NOW));
    let root = &home.data;
    let receipt = pm_learn::Receipt {
        channel: "C0PM",
        ts: "1792618200.000001",
    };
    pm_learn::remember(root, DAY, DRAFT, DRAFT).unwrap();
    pm_learn::save_sent(root, DAY, SENT, Some(&receipt), &ProsePromises).unwrap();
    home.write("work/feed/events.jsonl", &jsonl(&[event(ID, "me")]));
    home.write(
        "work/feed/originals.jsonl",
        &jsonl(&[json!({"id":ID,"text":EDIT})]),
    );
    assert_eq!(
        pm_learn::pm_sent_text(root, DAY).unwrap().as_deref(),
        Some(EDIT)
    );

    let (inside, entered) = mpsc::channel();
    let (release, go) = mpsc::channel();
    let writer_root = root.clone();
    let writer = std::thread::spawn(move || {
        pm_learn::save_sent(&writer_root, DAY, MANUAL, None, &PauseWriter(inside, go)).unwrap();
    });
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let (ready, started) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let reader = {
        let (root, ready, done) = (root.clone(), ready.clone(), done.clone());
        std::thread::spawn(move || {
            ready.send(()).unwrap();
            done.send(pm_learn::pm_sent_text(&root, DAY).unwrap().unwrap())
                .unwrap();
        })
    };
    let learner = {
        let root = root.clone();
        std::thread::spawn(move || {
            ready.send(()).unwrap();
            pm_learn::learn_sent(&root, DAY, &ProsePromises).unwrap();
            done.send("learned".to_owned()).unwrap();
        })
    };
    for _ in 0..2 {
        started.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    let while_writing = finished.recv_timeout(Duration::from_millis(200));
    release.send(()).unwrap();
    writer.join().unwrap();
    assert_eq!(while_writing, Err(mpsc::RecvTimeoutError::Timeout));
    let mut after = [
        finished.recv_timeout(Duration::from_secs(5)).unwrap(),
        finished.recv_timeout(Duration::from_secs(5)).unwrap(),
    ];
    after.sort();
    assert_eq!(after, [MANUAL, "learned"]);
    reader.join().unwrap();
    learner.join().unwrap();
    assert!(!root.join(pm_learn::receipt_relative(DAY)).exists());
    assert_eq!(home.read(&pm_learn::sent_relative(DAY)).trim(), MANUAL);
}

/// The real Slack connector keeps the recipient, and two app sends and a manual
/// record leave one complete text and receipt pair.
#[test]
fn a_pulled_message_and_two_writers_keep_one_complete_pair() {
    use careerbrew_day::promises::PromiseRecorder;
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::Duration;

    struct Pause(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl PromiseRecorder for Pause {
        fn record(&self, _: &Path, _: &str, _: &str, _: &str) -> careerbrew_day::Result<()> {
            self.0.send(()).unwrap();
            self.1.recv_timeout(Duration::from_secs(5)).unwrap();
            Ok(())
        }
    }

    let _guard = ENV.lock().unwrap();
    let connectors = r#"{"connectors":[{"kind":"slack","token":"env:CB_SYNTH_SLACK"}]}"#;
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\npm_slack: U0ALEX\n"),
        ("work/connectors.yaml", connectors),
    ]);
    drop(home.front(NOW));
    let root = &home.data;
    let recorded = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/http/feed"
    );
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", recorded),
        ("CB_SYNTH_SLACK", "synthetic"),
    ];
    let own = "yes, after lunch";
    pm_learn::remember(root, DAY, own, own).unwrap();
    let (code, out, err) = home.run_with(NOW, &envs, &["work", "feed", "pull"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        pm_learn::pm_sent_text(root, DAY).unwrap().as_deref(),
        Some(own)
    );

    let receipt = |ts| pm_learn::Receipt {
        channel: "C0PM",
        ts,
    };
    let first = receipt("1792618200.000001");
    pm_learn::save_sent(root, DAY, SENT, Some(&first), &ProsePromises).unwrap();
    let (inside, entered) = mpsc::channel();
    let (release, go) = mpsc::channel();
    let app = {
        let root = root.clone();
        std::thread::spawn(move || {
            let second = pm_learn::Receipt {
                channel: "C0PM",
                ts: "1792618210.000001",
            };
            pm_learn::save_sent(&root, DAY, EDIT, Some(&second), &Pause(inside, go)).unwrap();
        })
    };
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let (done, finished) = mpsc::channel();
    let owner = {
        let root = root.clone();
        std::thread::spawn(move || {
            pm_learn::save_sent(&root, DAY, MANUAL, None, &ProsePromises).unwrap();
            done.send(()).unwrap();
        })
    };
    let while_writing = finished.recv_timeout(Duration::from_millis(200));
    release.send(()).unwrap();
    app.join().unwrap();
    owner.join().unwrap();
    assert_eq!(while_writing, Err(mpsc::RecvTimeoutError::Timeout));
    assert_eq!(home.read(&pm_learn::sent_relative(DAY)).trim(), MANUAL);
    assert!(!root.join(pm_learn::receipt_relative(DAY)).exists());
}

/// Slack answers without a message identity: a later edit of some message
/// cannot replace the recorded text.
#[test]
fn an_app_send_without_an_identity_keeps_the_recorded_text() {
    let _guard = ENV.lock().unwrap();
    let connectors = r#"{"connectors":[{"kind":"slack","token":"env:CB_SYNTH_SLACK"}]}"#;
    let home = Home::new(&[
        (
            "settings.yaml",
            "timezone: Etc/UTC\npm_slack: '#team-updates'\n",
        ),
        ("work/connectors.yaml", connectors),
    ]);
    drop(home.front(NOW));
    let replies = home.base.join("replies/slack.com");
    fs::create_dir_all(&replies).unwrap();
    fs::write(replies.join("api_chat.postMessage.json"), r#"{"ok": true}"#).unwrap();
    let folder = home.base.join("replies");
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", folder.to_str().unwrap()),
        ("CB_SYNTH_SLACK", "synthetic"),
    ];
    let args = ["day", "send", "--yes", "--text", SENT];
    let (code, out, err) = home.run_with(NOW, &envs, &args);
    assert_eq!(code, 0, "{out}{err}");
    home.write("work/feed/events.jsonl", &jsonl(&[event(ID, "me")]));
    home.write(
        "work/feed/originals.jsonl",
        &jsonl(&[json!({"id":ID,"text":EDIT})]),
    );
    // `day send` posts and records the subject line above the text.
    let posted = format!("*Daily update {DAY}*\n{SENT}");
    assert_eq!(
        pm_learn::pm_sent_text(&home.data, DAY).unwrap().as_deref(),
        Some(posted.as_str())
    );
}
