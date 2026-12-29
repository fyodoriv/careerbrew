//! The `policy-vectors` binary against the answers recorded from the frozen
//! Python policy code, over every set. Synthetic canaries only; no Python.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const RECORD: &str = include_str!("fixtures/vecdriver/policy.json");

/// Rebuild the five synthetic probes the recorder kept out of the tree, and
/// check the bytes against the digest taken before they were taken out.
fn vectors(record: &Value) -> Result<String, String> {
    let text = record["generator"]
        .as_str()
        .ok_or("missing policy vectors")?
        .replace(
            "<scrub-token>",
            &["key AKIA", "ABCDEFGHIJKLMNOP leaked"].concat(),
        )
        .replace(
            "<scrub-long-token>",
            &format!("token {} here", "a1".repeat(20)),
        )
        .replace(
            "<scrub-ipv4>",
            &format!("server {}:8080 was down", ["10", "0", "0", "12"].join(".")),
        )
        .replace("<scrub-ipv6>", &["host [fe80", "::1]:443 ok"].concat())
        .replace(
            "<scrub-phone>",
            &format!("call +1 {}", ["555", "123", "4567"].join("-")),
        );
    if record["start"] != format!("{:x}", Sha256::digest(text.as_bytes())) {
        return Err("stale policy vectors".into());
    }
    Ok(text)
}

fn results(answer: &str) -> BTreeMap<String, Value> {
    let answer: Value = serde_json::from_str(answer).expect("an answer in JSON");
    answer["results"]
        .as_array()
        .expect("a results list")
        .iter()
        .map(|row| {
            let id = row["id"].as_str().expect("a case id").to_owned();
            (id, row["output"].clone())
        })
        .collect()
}

/// Recorded Python sources that changed after the recording. A source that
/// left the tree has nothing to compare.
fn stale_sources(root: &Path, record: &Value) -> Vec<String> {
    let sources = record["sources"].as_array().expect("recorded sources");
    assert!(!sources.is_empty(), "no recorded source");
    sources
        .iter()
        .filter_map(|source| {
            let path = source["path"].as_str().expect("a source path");
            let bytes = std::fs::read(root.join(path)).ok()?;
            let now = format!("{:x}", Sha256::digest(&bytes));
            (source["sha256"] != now).then(|| path.to_owned())
        })
        .collect()
}

/// The differing case ids of one set, extra and missing ones included.
fn differing(expected: &str, actual: &str) -> Vec<String> {
    let (expected, actual) = (results(expected), results(actual));
    let mut ids = expected
        .keys()
        .chain(actual.keys())
        .filter(|id| expected.get(*id) != actual.get(*id))
        .cloned()
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    ids
}

fn run(home: &Path, args: &[&std::ffi::OsStr]) -> String {
    let candidate =
        Path::new(env!("CARGO_BIN_EXE_careerbrew-xtask")).with_file_name("policy-vectors");
    assert!(
        candidate.is_file(),
        "build it first: cargo build -p careerbrew-policy"
    );
    let output = Command::new(candidate)
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", "2026-10-19T09:00:00")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn policy_vectors_match_every_recorded_answer() {
    let record: Value = serde_json::from_str(RECORD).unwrap();
    let text = vectors(&record).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("vectors.json");
    std::fs::write(&file, &text).unwrap();
    assert_eq!(
        run(scratch.path(), &["unicode-version".as_ref()]).trim(),
        record["version"].as_str().unwrap().trim()
    );
    let generated: Value = serde_json::from_str(&text).unwrap();
    let sets = generated["sets"].as_object().unwrap();
    let answers = record["answers"].as_object().unwrap();
    assert_eq!(sets.len(), 11);
    assert!(sets.keys().eq(answers.keys()), "a set has no answer");
    let mut cases = 0;
    for (set, rows) in sets {
        let expected = answers[set].as_str().unwrap();
        cases += rows.as_array().unwrap().len();
        assert_eq!(results(expected).len(), rows.as_array().unwrap().len());
        let actual = run(scratch.path(), &[set.as_ref(), file.as_os_str()]);
        // Intentional (#3146): Python cut a request's texts and a long note.
        // Native keeps the whole request and refuses the note with its limit.
        let changed: &[&str] = if set == "approvals" {
            let new = results(&actual);
            let asked = rows.as_array().unwrap();
            let asked = asked
                .iter()
                .find(|row| row["id"] == "request-long")
                .unwrap();
            let kept = &new["request-long"]["ok"]["value"];
            for key in ["title", "detail", "by"] {
                assert_eq!(kept[key], asked[key], "{key}");
            }
            let refused = new["decide-reject"].to_string();
            assert!(refused.contains("the limit is 1000"), "{refused}");
            &["decide-reject", "request-long"]
        } else {
            &[]
        };
        assert_eq!(differing(expected, &actual), changed, "{set}");
    }
    assert_eq!(cases, 276);
}

#[test]
fn a_changed_vector_and_a_changed_answer_are_caught() {
    let mut record: Value = serde_json::from_str(RECORD).unwrap();
    let expected = record["answers"]["canary-core"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut changed: Value = serde_json::from_str(&expected).unwrap();
    let id = changed["results"][0]["id"].clone();
    changed["results"][0]["output"] = json!("planted");
    assert_eq!(
        differing(&expected, &changed.to_string()),
        vec![id.as_str().unwrap().to_owned()]
    );
    record["generator"] = json!(format!("{} ", record["generator"].as_str().unwrap()));
    assert_eq!(vectors(&record).unwrap_err(), "stale policy vectors");
}

#[test]
fn recorded_python_sources_match_the_tree() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut record: Value = serde_json::from_str(RECORD).unwrap();
    assert_eq!(stale_sources(root, &record), Vec::<String>::new());
    // A planted change and a removed file, on a synthetic source.
    let scratch = tempfile::tempdir().unwrap();
    std::fs::write(scratch.path().join("source.py"), "changed").unwrap();
    record["sources"] = json!([
        {"path": "source.py", "sha256": "0".repeat(64)},
        {"path": "gone.py", "sha256": "0".repeat(64)},
    ]);
    assert_eq!(stale_sources(scratch.path(), &record), vec!["source.py"]);
}
