//! Native rust-05 provider, replacement and lock checks on temporary homes.
use careerbrew_vault::{
    atomic::{self, WritePoint},
    backup,
    canon::Canon,
    events,
    json_yaml::json_read,
    keyfile::{self, KeyFacts},
    receipts::{ReceiptError, Receipts, Runtime},
    settings,
    store::Store,
};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::Path,
    process::Command,
    sync::{mpsc, Barrier},
    thread,
    time::Duration,
};

#[test]
fn providers_share_the_selected_key_and_keep_the_default_separate() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let root = home.join("records");
    fs::create_dir(&root).unwrap();
    let facts = KeyFacts {
        home,
        data_root: &root,
        env_key_file: None,
        has_sealed_data: &|| false,
    };
    let default = keyfile::key_path(None, home).unwrap();
    let other = home.join("other/key");
    let missing = keyfile::load_key(false, Some(&other), &facts).unwrap_err();
    assert!(matches!(missing,keyfile::KeyError::Missing(ref p) if p==&other));
    assert!(missing.to_string().contains("backup key missing"));
    let made = keyfile::load_key(true, Some(&other), &facts).unwrap();
    assert!(fs::read(&other).unwrap() == made);
    let swapped = home.join("swapped/key");
    let key = backup::load_key(&root, &swapped, true).unwrap();
    assert!(fs::read(&swapped).unwrap() == key.as_bytes());
    assert!(!default.try_exists().unwrap());
    let made = keyfile::load_key(true, None, &facts).unwrap();
    assert_eq!(fs::metadata(&default).unwrap().mode() & 0o777, 0o600);
    assert!(backup::load_key(&root, &default, false).unwrap().as_bytes() == made);
    assert!(keyfile::load_key(false, None, &facts).unwrap() == made);

    // The sealed-file probe runs after the initial check and before create_new.
    let race = home.join("race.key");
    let other_won = || {
        fs::copy(&default, &race).unwrap();
        false
    };
    let raced = KeyFacts {
        has_sealed_data: &other_won,
        ..facts
    };
    assert!(keyfile::load_key(true, Some(&race), &raced).unwrap() == made);
    assert!(fs::read(race).unwrap() == made);
}

struct Fixed;
impl events::Clock for Fixed {
    fn stamp(&self) -> String {
        "2026-01-01T00:00:00Z".into()
    }
    fn version(&self) -> String {
        "1".into()
    }
}

#[test]
fn only_clean_events_reach_the_log_in_sorted_json_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let fields = json_read(r#"{"status":"ok","note":"synthetic free text"}"#).unwrap();
    let row = events::record("config.set", &fields, "t", "1").unwrap();
    assert_eq!(
        row,
        json_read(r#"{"ts":"t","v":"1","event":"config.set","status":"ok"}"#).unwrap()
    );
    let path = events::log_path(root);
    events::emit(root, Some("off"), "config.set", &fields, &Fixed).unwrap();
    assert!(!path.try_exists().unwrap());
    events::emit(root, Some("on"), "config.set", &fields, &Fixed).unwrap();
    events::write_row(root, &json_read(r#"{"b":1,"a":"x"}"#).unwrap()).unwrap();
    let log = fs::read_to_string(path).unwrap();
    let lines: Vec<_> = log.lines().collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(lines[0]).unwrap(),
        serde_json::json!({"ts":"2026-01-01T00:00:00Z","v":"1","event":"config.set","status":"ok"})
    );
    assert_eq!(lines[1], r#"{"a": "x", "b": 1}"#);
}

#[test]
fn replacements_are_unique_and_a_failed_swap_cleans_only_its_own_temp() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let target = root.join("synthetic.txt");
    fs::write(&target, b"one").unwrap();
    let mut names = Vec::new();
    for value in [b"two".as_slice(), b"three"] {
        atomic::write_bytes_with(&target, value, |at| {
            if at == WritePoint::BeforeRename {
                let files: Vec<_> = fs::read_dir(root)?
                    .map(|e| e.unwrap().path())
                    .filter(|p| p != &target)
                    .collect();
                assert_eq!(files.len(), 1);
                names.push(files[0].clone());
            }
            Ok(())
        })
        .unwrap();
    }
    assert_ne!(names[0], names[1]);
    let fail = |at| {
        if at == WritePoint::BeforeRename {
            Err(io::Error::other("synthetic swap failure"))
        } else {
            Ok(())
        }
    };
    assert!(atomic::write_bytes_with(&target, b"four", fail).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"three");
    let empty = root.join("notes");
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    assert!(atomic::write_text_with(&empty.join("a.txt"), None, false, "synthetic", fail).is_err());
    assert_eq!(fs::read_dir(empty).unwrap().count(), 0);
}

// Acquire the Python sibling by name, independently of the Rust lock helper.
fn waits_for(path: &Path, action: impl FnOnce() + Send + 'static) {
    let lock = fs::File::options()
        .append(true)
        .create(true)
        .open(path)
        .unwrap();
    lock.lock().unwrap();
    let (started, ready) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let worker = thread::spawn(move || {
        started.send(()).unwrap();
        action();
        finished.send(()).unwrap();
    });
    ready.recv_timeout(Duration::from_secs(10)).unwrap();
    let result = done.recv_timeout(Duration::from_millis(300));
    drop(lock);
    assert_eq!(
        result,
        Err(mpsc::RecvTimeoutError::Timeout),
        "writer did not wait for {path:?}"
    );
    done.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.join().unwrap();
}

fn config(root: &Path, args: &[&str]) -> String {
    let home = root.parent().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .arg("config")
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("CAREERBREW_HOME", root)
        .env("CAREERBREW_KEY_FILE", home.join("key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {:?}",
        output.status.code()
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn encrypted_settings_round_trip_and_unsetting_twice_writes_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("records");
    fs::create_dir(&root).unwrap();
    let key = backup::load_key(&root, &dir.path().join("key"), true).unwrap();
    let provider = |_| Ok(key.clone());
    let store = Store::new(&root, true, &provider);
    let empty = Canon::Map(vec![]);
    assert_eq!(settings::read_settings(&store).unwrap(), empty);
    let path = settings::settings_path(&root);
    let three = json_read(r#"{"questions_per_day":3}"#).unwrap();
    settings::write_settings(&store, &three).unwrap();
    assert!(fs::read(&path).unwrap().starts_with(b"CBV1"));
    assert_eq!(store.read_yaml(&path, Canon::Null, false).unwrap(), three);
    assert_eq!(settings::read_settings(&store).unwrap(), three);
    config(&root, &["set", "questions_per_day", "4"]);
    assert_eq!(
        settings::read_settings(&store).unwrap(),
        json_read(r#"{"questions_per_day":4}"#).unwrap()
    );
    config(&root, &["unset", "questions_per_day"]);
    assert_eq!(settings::read_settings(&store).unwrap(), empty);
    let before = fs::File::open(&path).unwrap();
    config(&root, &["unset", "questions_per_day"]);
    assert_eq!(
        before.metadata().unwrap().ino(),
        fs::metadata(path).unwrap().ino()
    );
}

#[test]
fn setting_and_unsetting_wait_for_the_same_lock() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("records");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    for (args, expected) in [
        (vec!["set", "work_start", "08:00"], "08:00"),
        (vec!["unset", "work_start"], "09:00"),
    ] {
        let copy = root.clone();
        waits_for(&root.join(".settings.yaml.lock"), move || {
            config(&copy, &args);
        });
        let shown = config(&root, &["show"]);
        let mut row = shown
            .lines()
            .find(|line| line.starts_with("work_start "))
            .unwrap()
            .split_whitespace();
        assert_eq!(row.nth(1), Some(expected));
    }
}

fn no_key(_: bool) -> Result<String, atomic::StoreError> {
    panic!("plaintext needs no key")
}

#[test]
fn plaintext_append_waits_for_the_upsert_lock() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let logs = root.join("logs");
    fs::create_dir(&logs).unwrap();
    let path = logs.join("synthetic.jsonl");
    let row = json_read(r#"{"id":"a"}"#).unwrap();
    let copy = root.clone();
    let target = path.clone();
    let saved = row.clone();
    waits_for(&logs.join(".synthetic.jsonl.lock"), move || {
        Store::new(&copy, true, &no_key)
            .append_jsonl(&target, &[saved])
            .unwrap();
    });
    assert_eq!(
        Store::new(&root, true, &no_key)
            .read_jsonl(&path, false)
            .unwrap(),
        [row]
    );
    assert!(fs::read_to_string(path).unwrap().starts_with('{'));
}

struct Approval<'a> {
    id: &'a str,
    deciding: Option<&'a Path>,
}

impl Runtime for Approval<'_> {
    fn new_id(&self) -> String {
        self.id.to_owned()
    }
    fn now(&self) -> String {
        // decide obtains its timestamp after load and before save. Verify the
        // actual sibling is still held at that point in each writer.
        if let Some(path) = self.deciding {
            let probe = fs::File::options().append(true).open(path).unwrap();
            assert!(matches!(
                probe.try_lock(),
                Err(fs::TryLockError::WouldBlock)
            ));
        }
        "2026-01-01T00:00:00+00:00".into()
    }
    fn emit(&self, _: &str, _: &str) -> Result<(), ReceiptError> {
        Ok(())
    }
}

fn request(root: &Path, id: &str) {
    let store = Store::new(root, false, &no_key);
    Receipts::new(&store, &Approval { id, deciding: None })
        .request(&format!("synthetic ask {id}"), "", "agent")
        .unwrap();
}

fn decide(root: &Path, id: &str) {
    let store = Store::new(root, false, &no_key);
    Receipts::new(
        &store,
        &Approval {
            id,
            deciding: Some(&root.join(".approvals.json.lock")),
        },
    )
    .decide(id, "approved", "")
    .unwrap();
}

fn stored(root: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(root.join("approvals.json")).unwrap()).unwrap()
}

#[test]
fn requesting_and_deciding_both_wait_for_the_approval_lock() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join(".approvals.json.lock");
    let copy = root.to_owned();
    waits_for(&path, move || request(&copy, "abc00001"));
    let rows = stored(root);
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["title"], "synthetic ask abc00001");
    let copy = root.to_owned();
    waits_for(&path, move || decide(&copy, "abc00001"));
    assert_eq!(stored(root)[0]["status"], "approved");
}

#[test]
fn simultaneous_decisions_preserve_both_updates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for run in 0..50 {
        let ids = [format!("a{run:07}"), format!("b{run:07}")];
        for id in &ids {
            request(root, id);
        }
        let start = Barrier::new(2);
        thread::scope(|group| {
            for id in &ids {
                group.spawn(|| {
                    start.wait();
                    decide(root, id);
                });
            }
        });
        let saved = stored(root);
        let rows = saved.as_array().unwrap();
        assert_eq!(rows.len(), (run + 1) * 2);
        for id in ids {
            let row = rows.iter().find(|r| r["id"] == id).unwrap();
            assert_eq!(row["status"], "approved", "run {run}");
        }
    }
}

#[test]
fn malformed_approval_lookup_reports_only_the_fixed_error() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("records");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    let path = root.join("approvals.json");
    let records = br#"[{"id":"a1","status":"SYNTHCANARY","title":"Review","at":"now"}]"#;
    fs::write(&path, records).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["approvals", "show", "a1"])
        .env_clear()
        .env("HOME", home.path())
        .env("CAREERBREW_HOME", &root)
        .env("CAREERBREW_KEY_FILE", home.path().join("key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("PATH", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        output.stdout,
        b"error: approvals record 0: unknown status\n"
    );
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read(path).unwrap(), records);
}

#[test]
fn approval_readers_and_writers_validate_the_entire_queue() {
    use careerbrew_policy::{approvals, vectors::Out, Rules};
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("approvals.json");
    let store = Store::new(dir.path(), false, &no_key);
    let runtime = Approval {
        id: "new",
        deciding: None,
    };
    let queue = Receipts::new(&store, &runtime);
    assert!(queue.pending().unwrap().is_empty());
    assert!(queue.guidance(10).unwrap().is_empty());
    let pending = json!({"id":"a1","title":"Open a PR","at":"2026-11-01T09:00:00+00:00","status":"pending","note":""});
    let done = json!({"id":"a2","title":"Ship it","at":"2026-11-01T09:00:00+00:00","status":"rejected","note":"ask first","decided_at":"2026-11-02T09:00:00+00:00"});
    let canary = "SYNTHCANARY";
    let mut invalid = vec![
        (json!([canary]), "approvals record 0: not an object"),
        (json!({"id":canary}), "approvals file: not a list"),
    ];
    for (key, message) in [
        ("id", "approvals record 0: missing id"),
        ("status", "approvals record 0: missing status"),
        ("title", "approvals record 0: missing title"),
        ("at", "approvals record 0: missing at"),
        (
            "decided_at",
            "approvals record 0: decided without decided_at",
        ),
    ] {
        let mut row = if key == "decided_at" {
            done.clone()
        } else {
            pending.clone()
        };
        if key == "id" {
            row[key] = serde_json::Value::Null;
        } else {
            row.as_object_mut().unwrap().remove(key);
        }
        row[if key == "decided_at" {
            "note"
        } else {
            "detail"
        }] = json!(canary);
        invalid.push((json!([row]), message));
    }
    let mut unknown = pending.clone();
    unknown["status"] = json!(canary);
    invalid.push((json!([unknown]), "approvals record 0: unknown status"));
    let mut duplicate = pending.clone();
    duplicate["title"] = json!(canary);
    invalid.push((
        json!([pending, duplicate]),
        "approvals record 1: duplicate id",
    ));
    for (records, message) in invalid {
        let bytes = serde_json::to_vec(&records).unwrap();
        fs::write(&path, &bytes).unwrap();
        let error =
            approvals::validate_records(&Rules::python(), &Out::from_value(&records)).unwrap_err();
        assert_eq!(
            (error.class, error.message.as_str()),
            ("ApprovalRecordError", message)
        );
        for error in [
            queue.pending().unwrap_err(),
            queue.guidance(10).unwrap_err(),
            queue.get("a1").unwrap_err(),
            queue.decide("a1", "approved", "").unwrap_err(),
            queue.request("a new ask", "", "agent").unwrap_err(),
        ] {
            let ReceiptError::Policy(problem) = error else {
                panic!("expected a policy error")
            };
            assert_eq!(
                (problem.class, problem.message.as_str()),
                ("ApprovalRecordError", message)
            );
        }
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let valid = json!([pending, done]);
    fs::write(&path, serde_json::to_vec(&valid).unwrap()).unwrap();
    assert_eq!(queue.pending().unwrap(), [Out::from_value(&pending)]);
    assert_eq!(queue.get("a2").unwrap(), Out::from_value(&done));
    let guidance = queue.guidance(10).unwrap();
    assert_eq!(guidance.len(), 1);
    let row: serde_json::Value = serde_json::from_str(&guidance[0].dumps(false)).unwrap();
    assert_eq!(
        row,
        json!({"status":"rejected","title":"Ship it","note":"ask first","at":done["decided_at"]})
    );
    let decided = queue.decide("a1", "approved", "").unwrap();
    let row: serde_json::Value = serde_json::from_str(&decided.dumps(false)).unwrap();
    assert_eq!(row["status"], "approved");
    let ReceiptError::Policy(error) = queue.get("zz").unwrap_err() else {
        panic!("expected key error")
    };
    assert_eq!(error.class, "KeyError");
}
