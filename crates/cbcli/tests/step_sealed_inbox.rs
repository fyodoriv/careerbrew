//! The same inbox refresh in plaintext and encrypted homes.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup, Side};
use std::fs;
use std::path::Path;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const INBOX: &str = "day/inbox.json";
const ARGS: &[&str] = &["day", "inbox"];
const KEPT: &str = r#"{"items":[{"id":"plugin-aaaa1111","type":"proposal","kind":"plugin","status":"dismissed","data":{"plugin":"demo","ref":"r1"}}]}"#;

fn home(sealed: bool, terms: bool, existing: bool) -> Home {
    let mut h = oracle::prepare_setup(&Setup {
        id: "sealed-inbox",
        cli: &[],
        files: &[],
    });
    common::native_checkout(&mut h);
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    fs::create_dir_all(&root).unwrap();
    let key = if sealed {
        Some(
            careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
                .unwrap(),
        )
    } else {
        fs::write(root.join(".plaintext"), "").unwrap();
        None
    };
    if terms {
        fs::write(root.join("sensitive-terms.txt"), "proposal\ngoal\n").unwrap();
    }
    if existing {
        fs::create_dir_all(root.join("day")).unwrap();
        let bytes = match &key {
            Some(key) => careerbrew_vault::seal(key, KEPT.as_bytes()).unwrap(),
            None => KEPT.as_bytes().to_vec(),
        };
        fs::write(root.join(INBOX), bytes).unwrap();
    }
    h
}

#[test]
fn refreshes_like_python_and_preserves_decisions() {
    strict(NOW);
    for existing in [false, true] {
        let mut reference = None;
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let h = home(sealed, terms, existing);
            oracle::assert_same(&h, ARGS, true, "day inbox");
            let bytes = fs::read(h.data.join(INBOX)).unwrap();
            assert_eq!(bytes.starts_with(careerbrew_vault::MAGIC), sealed);
            let text = if sealed {
                let key = fs::read_to_string(&h.key).unwrap();
                careerbrew_vault::open(Some(key.trim()), &bytes).unwrap()
            } else {
                bytes
            };
            let inbox: serde_json::Value = serde_json::from_slice(&text).unwrap();
            let items = inbox["items"].as_array().unwrap();
            assert!(items.iter().any(|i| i["kind"] == "goal"));
            assert_eq!(items.iter().any(|i| i["status"] == "dismissed"), existing);
            assert_eq!(reference.get_or_insert_with(|| text.clone()), &text);
        }
    }
}

#[test]
fn refuses_bad_keys_before_creating_a_lock_or_key() {
    strict(NOW);
    let other = home(true, false, true);
    common::restore(&other);
    let events = careerbrew_feed::feed::events_path(Path::new(""));
    for name in [
        INBOX,
        events.to_str().unwrap(),
        "work/tasks.yaml",
        "work/evidence.jsonl",
        "settings.yaml",
        "ladders/sample.yaml",
    ] {
        for missing in [true, false] {
            let h = home(true, false, false);
            common::restore(&h);
            let record = h.data.join(name);
            fs::create_dir_all(record.parent().unwrap()).unwrap();
            fs::copy(other.data.join(INBOX), record).unwrap();
            if missing {
                fs::remove_file(&h.key).unwrap();
            }
            let before = snapshot(&h.data);
            let got = common::observe_current(&h, ARGS, &Side::Native);
            assert_eq!(got.code, Some(64), "{name}, missing={missing}");
            assert!(got.stdout.is_empty() && got.events.is_empty());
            assert!(before == snapshot(&h.data), "{name}, missing={missing}");
            assert_eq!(Path::new(&h.key).exists(), !missing);
        }
    }
}

fn snapshot(dir: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Option<Vec<u8>>> {
    let mut entries = std::collections::BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entries.extend(snapshot(&path));
            entries.insert(path, None);
        } else {
            let bytes = fs::read(&path).unwrap();
            entries.insert(path, Some(bytes));
        }
    }
    entries
}

const CLOSED: &str = r#"{"items":[{"id":"goal-c0a5abd6","type":"proposal","kind":"goal","status":"dismissed","decided_at":"2026-11-19T08:00:00+00:00","data":{}}]}"#;
const TASK: &str = "tasks:\n- id: t1\n  title: Review sample/demo#7\n  status: proposed\n  source: agent\n  why: requested\n";

fn seal_input(h: &Home, name: &str, text: &str) {
    let snap = h._dir.path().join("snap");
    let key = fs::read_to_string(snap.join("home/backup.key")).unwrap();
    let path = snap.join("data").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        careerbrew_vault::seal(key.trim(), text.as_bytes()).unwrap(),
    )
    .unwrap();
}

#[test]
fn sealed_proposal_and_previously_closed_goal_match_python() {
    strict(NOW);
    for closed in [false, true] {
        let h = home(true, false, false);
        if closed {
            seal_input(&h, INBOX, CLOSED);
        } else {
            seal_input(&h, "work/tasks.yaml", TASK);
            seal_input(
                &h,
                "work/evidence.jsonl",
                r#"{"kind":"pr","id":"pr:sample/demo#7","at":"2026-11-19T09:00:00+00:00","title":"Synthetic change","tags":[],"state":"merged"}"#,
            );
        }
        oracle::assert_same(&h, ARGS, true, "sealed candidate");
        let key = fs::read_to_string(&h.key).unwrap();
        let bytes = fs::read(h.data.join(INBOX)).unwrap();
        assert!(bytes.starts_with(careerbrew_vault::MAGIC));
        let text = careerbrew_vault::open(Some(key.trim()), &bytes).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&text).unwrap();
        let items = doc["items"].as_array().unwrap();
        if closed {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0]["status"], "dismissed");
        } else {
            assert!(items.iter().any(|i| i["kind"] == "agent-task"));
        }
    }
}

fn unchanged(h: &Home) {
    let before = snapshot(&h.data);
    let key = fs::read(&h.key).ok();
    let got = common::observe_current(h, ARGS, &Side::Native);
    assert_eq!(got.code, Some(64));
    assert!(got.stdout.is_empty() && got.events.is_empty());
    assert!(before == snapshot(&h.data), "changed a path or record");
    assert!(key == fs::read(&h.key).ok(), "changed the key");
}

#[test]
fn answered_decision_with_proposal_matches_python() {
    strict(NOW);
    let h = home(true, false, false);
    seal_input(&h, "work/tasks.yaml", TASK);
    seal_input(
        &h,
        INBOX,
        r#"{"items":[{"id":"question-1","type":"question","kind":"impact","status":"answered","data":{},"decided_at":"2026-11-19T08:00:00+00:00"}]}"#,
    );
    oracle::assert_same(&h, ARGS, true, "answered decision with a proposal");
}

#[test]
fn malformed_plain_inbox_in_keyless_home_creates_nothing() {
    strict(NOW);
    let h = home(false, false, true);
    common::restore(&h);
    fs::remove_file(h.data.join(".plaintext")).unwrap();
    assert!(!Path::new(&h.key).exists());
    fs::write(
        h.data.join(INBOX),
        r#"{"items":[{"id":"goal-c0a5abd6","status":"open","type":"question","kind":"goal"}]}"#,
    )
    .unwrap();
    unchanged(&h);
}

#[test]
fn damaged_ciphertext_and_linked_tasks_never_create_a_key() {
    strict(NOW);
    let h = home(true, false, true);
    common::restore(&h);
    let path = h.data.join(INBOX);
    let mut bytes = fs::read(&path).unwrap();
    bytes.truncate(bytes.len() / 2);
    fs::write(path, bytes).unwrap();
    unchanged(&h);

    let h = home(true, false, false);
    seal_input(&h, "work/tasks.yaml", TASK);
    common::restore(&h);
    let path = h.data.join("work/tasks.yaml");
    let outside = h._dir.path().join("tasks");
    fs::rename(&path, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    fs::remove_file(&h.key).unwrap();
    unchanged(&h);
    assert!(path.is_symlink());
}

#[test]
fn concurrent_decision_is_merged_under_the_lock() {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    strict(NOW);
    let h = home(true, false, true);
    common::restore(&h);
    // Candidate collection follows the first inbox read. A pipe lets the
    // competing writer finish at that point without relying on a sleep.
    fs::create_dir_all(h.data.join("work")).unwrap();
    let path = h.data.join("work/tasks.yaml");
    let fifo = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: fifo is a live, nul-terminated path in this temporary home.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let lock = careerbrew_vault::lock::acquire_exact(&h.data.join("day/inbox.lock")).unwrap();
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, &h);
    let mut child = cmd.args(ARGS).stdout(Stdio::piped()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut tasks = loop {
        match fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
        {
            Ok(pipe) => break pipe,
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) && Instant::now() < deadline => {
                assert!(child.try_wait().unwrap().is_none());
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("no candidate reader: {e}");
            }
        }
    };
    let key = fs::read_to_string(&h.key).unwrap();
    let inbox = h.data.join(INBOX);
    fs::write(
        &inbox,
        careerbrew_vault::seal(key.trim(), CLOSED.as_bytes()).unwrap(),
    )
    .unwrap();
    drop(lock);
    // The reader holds the pipe open. The view reads the tasks again, so a
    // plain file takes the path before the pipe gets its text.
    fs::remove_file(&path).unwrap();
    fs::write(&path, "tasks: []\n").unwrap();
    tasks.write_all(b"tasks: []\n").unwrap();
    drop(tasks);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{:?}", out.stdout);
    assert_eq!(out.stdout, b"nothing to decide or answer\n");
    let body = careerbrew_vault::open(Some(key.trim()), &fs::read(inbox).unwrap()).unwrap();
    let actual: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        actual,
        serde_json::from_str::<serde_json::Value>(CLOSED).unwrap()
    );
}
