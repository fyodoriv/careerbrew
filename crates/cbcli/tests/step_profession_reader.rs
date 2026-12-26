//! The Python source reader that a profession check can still start
//! (`careerbrew_web::SOURCE_READER`), on its two refusals. The pinned recorder
//! runs the real script; the script is signed input, so a change to it needs a
//! new recording (#2463). Both refusals come before any network read.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};
use std::{fs, path::Path};

const TERM: &str = "syntheticpostingcanary";
const PROFILE: &str = "name: Synthetic Profile\n";

/// The key file's text: 32 synthetic bytes in URL-safe base64.
fn key(digit: &str) -> String {
    format!("{}A=", digit.repeat(42))
}

/// What the script prints for `request` on a home that `make` fills.
fn reply(name: &str, setup: &str, request: &Value, make: impl FnOnce(&Path, &Path)) -> Value {
    let inputs = json!([careerbrew_web::SOURCE_READER, setup, request]);
    oracle::answer(name, inputs, || {
        let dir = tempfile::tempdir().unwrap();
        let [home, data] = ["home", "data"].map(|folder| dir.path().join(folder));
        for folder in [&home, &data] {
            fs::create_dir_all(folder).unwrap();
        }
        let key_file = dir.path().join("key");
        make(&data, &key_file);
        let pinned = common::repo();
        let mut child = Command::new(pinned.join(".venv/bin/python"))
            .current_dir(&pinned)
            .args(["-c", careerbrew_web::SOURCE_READER])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", &home)
            .env("CAREERBREW_HOME", &data)
            .env("CAREERBREW_KEY_FILE", &key_file)
            .env("CAREERBREW_EVENTS", "off")
            .env("DO_NOT_TRACK", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run .venv/bin/python (uv sync)");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{name}: the reader failed");
        serde_json::from_slice(&output.stdout).unwrap()
    })
}

fn request(target: &str) -> Value {
    json!([
        "software developer",
        target,
        "CA",
        "remote",
        ["AI engineer=ai engineer@15-2051.00"],
        false
    ])
}

#[test]
fn the_source_reader_reports_a_wrong_profile_key() {
    let got = reply(
        "wrong-key",
        "a sealed profile, then another key",
        &request("AI engineer"),
        |data, key_file| {
            let sealed = careerbrew_vault::seal(&key("A"), PROFILE.as_bytes()).unwrap();
            fs::write(data.join("profile.yaml"), sealed).unwrap();
            fs::write(key_file, key("B")).unwrap();
        },
    );
    assert_eq!(got, json!({"error": "vault"}));
}

#[test]
fn the_source_reader_refuses_a_sensitive_term_without_echoing_it() {
    let got = reply(
        "sensitive-term",
        "the target profession is a sensitive term",
        &request(TERM),
        |data, _| fs::write(data.join("sensitive-terms.txt"), TERM).unwrap(),
    );
    assert_eq!(got, json!({"error": "privacy"}));
}
