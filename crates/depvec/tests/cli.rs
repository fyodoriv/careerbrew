//! The `careerbrew-depvec` binary: it answers a known set and refuses an
//! unknown one.
use std::fs::{File, TryLockError};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DEPVEC: &str = env!("CARGO_BIN_EXE_careerbrew-depvec");

fn run(set: &str) -> std::process::Output {
    let scratch = tempfile_dir(set);
    let file = scratch.join("vectors.json");
    std::fs::write(
        &file,
        r#"{"set": "json-yaml", "vectors": [{"id": "a", "op": "json-read", "input": "[1, 2.5]"}, {"id": "b", "op": "json-read", "input": "[1,"}]}"#,
    )
    .unwrap();
    let output = Command::new(DEPVEC).arg(set).arg(&file).output().unwrap();
    std::fs::remove_dir_all(scratch).unwrap();
    output
}

fn tempfile_dir(set: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("careerbrew-depvec-{}-{set}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_known_set_answers_every_vector() {
    let output = run("json-yaml");
    assert!(output.status.success());
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        answer["results"][0]["output"]["ok"],
        serde_json::json!({"t": "list", "v": [{"t": "int", "v": "1"}, {"t": "float", "v": "4004000000000000"}]})
    );
    assert_eq!(
        answer["results"][1]["output"],
        serde_json::json!({"error": true})
    );
}

#[test]
fn an_unknown_set_is_refused() {
    assert_eq!(run("no-such-set").status.code(), Some(2));
}

/// A lock file in its own folder, open in this process.
fn lock_file(name: &str) -> (std::path::PathBuf, File) {
    let path = tempfile_dir(name).join("case.lock");
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .unwrap();
    (path, file)
}

/// The other process tries the lock once.
fn probe(path: &std::path::Path, mode: &str) -> String {
    let output = Command::new(DEPVEC)
        .arg("lock-peer")
        .arg(path)
        .args([mode, "probe"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn the_peer_sees_a_lock_held_here() {
    let (path, file) = lock_file("held-here");
    file.lock().unwrap();
    assert_eq!(probe(&path, "exclusive"), "0");
    assert_eq!(probe(&path, "shared"), "0");
    file.unlock().unwrap();
    assert_eq!(probe(&path, "exclusive"), "1");
    file.lock_shared().unwrap();
    assert_eq!(probe(&path, "shared"), "1");
    assert_eq!(probe(&path, "exclusive"), "0");
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn a_lock_held_by_the_peer_is_seen_here_until_it_is_released() {
    for _ in 0..50 {
        a_lock_held_by_the_peer_is_seen_here_until_it_is_released_once();
    }
}

fn a_lock_held_by_the_peer_is_seen_here_until_it_is_released_once() {
    for mode in ["exclusive", "shared"] {
        let (path, file) = lock_file(&format!("held-there-{mode}"));
        let mut peer = Command::new(DEPVEC)
            .arg("lock-peer")
            .arg(&path)
            .args([mode, "hold"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = peer.stdin.take().unwrap();
        let mut output = BufReader::new(peer.stdout.take().unwrap()).lines();
        let mut word = || output.next().unwrap().unwrap();
        assert_eq!(word(), "ready");
        assert!(matches!(file.try_lock(), Err(TryLockError::WouldBlock)));
        match mode {
            "shared" => file.try_lock_shared().unwrap(),
            _ => assert!(matches!(
                file.try_lock_shared(),
                Err(TryLockError::WouldBlock)
            )),
        }
        file.unlock().unwrap();
        writeln!(input).unwrap();
        assert_eq!(word(), "released");
        // Allow a starting child to close inherited descriptors at exec.
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut result = file.try_lock();
        while matches!(result, Err(TryLockError::WouldBlock)) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            std::thread::sleep(remaining.min(Duration::from_millis(5)));
            if Instant::now() >= deadline {
                break;
            }
            result = file.try_lock();
        }
        result.unwrap();
        writeln!(input).unwrap();
        assert!(peer.wait().unwrap().success());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
