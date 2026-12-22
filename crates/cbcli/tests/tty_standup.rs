//! `work standup` on a terminal, against what the pinned Python prints,
//! writes and logs for the same synthetic home. Record
//! `fixtures/tty_standup.json` again:
//! `uv run python tests/oracles/tty_standup.py`.
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const EVENTS: &[&str] = &[
    "work.standup",
    "work.standup.notes",
    "work.standup.rows",
    "cli.error",
];
const FIELDS: &[&str] = &[
    "event", "status", "rows", "groups", "hidden", "actions", "on_rows", "gated", "passed",
    "failed", "talk", "extra", "proofs",
];

fn on_terminal(mut command: Command) -> (Option<i32>, String) {
    use std::{fs::File, io::Read, os::fd::FromRawFd, ptr};
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both descriptors are writable. Request default terminal settings.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: openpty returned two fresh descriptors. Transfer each exactly once.
    let (mut reader, terminal) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    let mut child = command
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal)
        .spawn()
        .unwrap();
    drop(command);
    let mut out = Vec::new();
    // Linux ends a PTY with EIO.
    let _ = reader.read_to_end(&mut out);
    let code = child.wait().unwrap().code();
    (code, String::from_utf8_lossy(&out).replace("\r\n", "\n"))
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn home_of(case: &Value, base: &Path) -> PathBuf {
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    for (name, body) in case["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body.as_str().unwrap()).unwrap();
    }
    root
}

fn masked(text: &str, base: &Path) -> String {
    text.replace(repo().to_str().unwrap(), "<repo>")
        .replace(base.to_str().unwrap(), "<base>")
}

/// Every file the command left in the data folder, but logs and locks.
fn written(root: &Path, base: &Path) -> Value {
    let mut out = Map::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            if name.starts_with("logs") {
                continue;
            }
            if path.is_dir() {
                dirs.push(path.clone());
            } else if !name.ends_with(".lock") {
                let text = std::fs::read_to_string(&path).unwrap();
                out.insert(name.to_owned(), json!(masked(&text, base)));
            }
        }
    }
    Value::Object(out)
}

fn events(root: &Path) -> Vec<Value> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(root.join("logs"))
        .map(|dir| dir.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    paths.sort();
    paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .flat_map(|p| {
            std::fs::read_to_string(p)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .collect::<Vec<_>>()
        })
        .filter(|row| EVENTS.contains(&row["event"].as_str().unwrap_or("")))
        .map(|row| {
            let kept: Map<String, Value> = FIELDS
                .iter()
                .filter_map(|key| Some(((*key).to_owned(), row.get(*key)?.clone())))
                .collect();
            Value::Object(kept)
        })
        .collect()
}

#[test]
fn work_standup_on_a_terminal_is_native_and_matches_python() {
    let record: Value = serde_json::from_str(include_str!("fixtures/tty_standup.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let mut failed = Vec::new();
    for case in cases {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = home_of(case, &base);
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(["work", "standup"])
            .args(case["args"].as_array().unwrap().iter().map(|a| {
                a.as_str()
                    .unwrap()
                    .replace("<base>", base.to_str().unwrap())
            }))
            .current_dir(repo())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &base)
            .env("CAREERBREW_HOME", &root)
            .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
            .env("CAREERBREW_NOW", case["now"].as_str().unwrap())
            .env("CAREERBREW_ENCRYPT", "off")
            .env("CAREERBREW_EVENTS", "on")
            .env("DO_NOT_TRACK", "1")
            .env("SHELL", "/bin/sh");
        let (code, stdout) = on_terminal(command);
        let got = json!({
            "code": code,
            "stdout": masked(&stdout, &base),
            "written": written(&root, &base),
            "events": events(&root),
        });
        let want = json!({
            "code": case["code"],
            "stdout": case["stdout"],
            "written": case["written"],
            "events": case["events"],
        });
        if got != want {
            failed.push(format!(
                "{}\n got: {got}\nwant: {want}",
                case["name"].as_str().unwrap()
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}
