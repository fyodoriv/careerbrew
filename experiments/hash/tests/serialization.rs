//! Exercise the binary with the exact ASCII input bytes from the Python cases.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek, Write},
    process::{Command, ExitStatus, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

fn run(input: &[u8]) -> (ExitStatus, Vec<u8>) {
    // File-backed streams keep a full pipe from blocking the deadline check.
    let mut stdin = tempfile::tempfile().unwrap();
    stdin.write_all(input).unwrap();
    stdin.rewind().unwrap();
    let mut stdout = tempfile::tempfile().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_careerbrew-hash-experiment"))
        .env_clear()
        .stdin(stdin)
        .stdout(stdout.try_clone().unwrap())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let Some(status) = child.wait_timeout(Duration::from_secs(5)).unwrap() else {
        let _ = child.kill();
        child.wait().unwrap();
        panic!("serialization exceeded five seconds");
    };
    stdout.rewind().unwrap();
    let mut bytes = Vec::new();
    stdout.read_to_end(&mut bytes).unwrap();
    (status, bytes)
}

fn matches(wire: &Value, case: &Value) -> bool {
    use std::fmt::Write;
    let mut hex = String::new();
    for byte in case["serialized"].as_str().unwrap().bytes() {
        write!(hex, "{byte:02x}").unwrap();
    }
    wire["serialized_hex"] == hex && wire["digest"] == case["digest"]
}

#[test]
fn forty_pinned_serializations_and_ids() {
    let reference: Value = serde_json::from_str(include_str!("cases.json")).unwrap();
    // The cases were recorded from this file. After #304 they stay as pinned answers.
    let package = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/careerbrew");
    match std::fs::read(package.join("changes.py")) {
        Ok(source) => assert_eq!(
            reference["source_sha256"],
            format!("{:x}", Sha256::digest(source))
        ),
        Err(error) => {
            // The December update bridge keeps a manifest without the package.
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
            assert!(!package.join("__init__.py").try_exists().unwrap());
        }
    }
    let cases = reference["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 40);
    for case in cases {
        let (status, bytes) = run(case["input"].as_str().unwrap().as_bytes());
        assert!(status.success(), "{case}");
        let wire: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(matches(&wire, case), "{case}: {wire}");
    }
}

#[test]
fn correct_id_cannot_hide_wrong_spacing() {
    let reference: Value = serde_json::from_str(include_str!("cases.json")).unwrap();
    let case = &reference["cases"][20];
    assert_eq!(case["serialized"], r#"{"a": 1, "z": null}"#);
    let compact = br#"{"a":1,"z":null}"#;
    let wrong: String = compact.iter().map(|b| format!("{b:02x}")).collect();
    assert!(!matches(
        &json!({"serialized_hex":wrong,"digest":case["digest"]}),
        case
    ));
}

#[test]
fn invalid_values_produce_no_stdout() {
    for input in [
        "1.5",
        r#"{"n":[1.5]}"#,
        "[1e2]",
        "18446744073709551616",
        "NaN",
        "Infinity",
        "9007199254740992",
        r#""\ud800""#,
        r#"{"a":1,"a":2}"#,
        "[[[[[null]]]]]",
    ] {
        let (status, bytes) = run(input.as_bytes());
        assert!(!status.success() && bytes.is_empty(), "{input}");
    }
}

#[test]
fn output_limit_includes_the_final_newline() {
    const LIMIT: usize = 131_072;
    let overhead = json!({"digest":"0".repeat(16),"serialized_hex":""})
        .to_string()
        .len()
        + 1;
    let max_chars = (LIMIT - overhead) / 2 - 2;
    let input = |count| serde_json::to_vec(&"a".repeat(count)).unwrap();
    let (accepted, bytes) = run(&input(max_chars));
    assert!(accepted.success());
    assert!(bytes.ends_with(b"\n") && bytes.len() <= LIMIT);
    let (rejected, bytes) = run(&input(max_chars + 1));
    assert!(!rejected.success() && bytes.is_empty());
}

#[test]
fn numeric_text_is_still_a_string() {
    for value in [
        r#""1.5""#,
        r#"{"n":"escaped \"1e3\""}"#,
        r#"{"$serde_json::private::Number":"1.5"}"#,
    ] {
        assert!(run(value.as_bytes()).0.success(), "{value}");
    }
}
