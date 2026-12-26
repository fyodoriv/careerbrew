//! Damaged imports must stop before the first write or external program.
mod common;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = vec![];
    for entry in fs::read_dir(root).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            files.extend(snapshot(&p));
            files.push((p, vec![]));
        } else {
            files.push((p.clone(), fs::read(p).unwrap()));
        }
    }
    files.sort();
    files
}

fn put(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn run(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(common::BIN)
        .args(args)
        .env_clear()
        .current_dir(root)
        .env("HOME", root)
        .env("CAREERBREW_HOME", root)
        .env("PATH", root.join("traps"))
        .env("CAREERBREW_KEY_FILE", root.join("backup.key"))
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00")
        .env("TZ", "UTC")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .output()
        .unwrap()
}

fn home() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, ".plaintext", "");
    for tool in [
        "python",
        "python3",
        "uv",
        "open",
        "xdg-open",
        "curl",
        "sendmail",
        "osascript",
    ] {
        let file = format!("traps/{tool}");
        put(root, &file, "#!/bin/sh\n: > \"$HOME/started\"\nexit 97\n");
        fs::set_permissions(root.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

fn refuses(root: &Path, args: &[&str], want: &str) {
    let before = snapshot(root);
    let out = run(root, args);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!("error: {want}. Nothing was changed.\n")
    );
    assert_eq!(snapshot(root), before);
}
fn repaired(root: &Path, args: &[&str]) {
    let out = run(root, args);
    assert!(out.status.success(), "{out:?}");
    assert!(!root.join("started").exists());
}

#[test]
fn feed_checks_every_line_before_ingest() {
    let dir = home();
    let root = dir.path();
    let args = ["work", "feed", "add", "input.jsonl"];
    let row = r#"{"id":"a","at":"2026-11-20T08:00:00Z","title":"Synthetic","source":"chat"}"#;
    for (key, old) in [
        ("id", "a"),
        ("at", "2026-11-20T08:00:00Z"),
        ("title", "Synthetic"),
    ] {
        for value in ["true", "[1]", r#"{"x":1}"#, "1.50"] {
            let bad = row.replace(&format!("\"{old}\""), value);
            put(root, "input.jsonl", &format!("{row}\n\n{bad}\n"));
            refuses(root,&args,&format!("input.jsonl, line 3: key {key} needs text (fix: write {key} as a quoted string)"));
        }
    }
    for value in ["123456", "\"2026-13-31\""] {
        put(
            root,
            "input.jsonl",
            &row.replace("\"2026-11-20T08:00:00Z\"", value),
        );
        refuses(root,&args,"input.jsonl, line 1: key at is not an ISO time (fix: write at as 2026-10-21T14:03:00Z)");
    }
    put(root, "input.jsonl", row);
    repaired(root, &args);
}
