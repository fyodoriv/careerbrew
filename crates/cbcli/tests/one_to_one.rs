//! Issue #10: predict the manager's review before a one-to-one, compare it
//! after the meeting, and keep each miss. New in Rust, so no recorded Python
//! answer exists. Synthetic points, links and ratings only.

use std::path::Path;
use std::process::{Command, Output};

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn output(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap()
}

/// The exit code and everything the command said.
fn run(home: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = output(home, args);
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

fn home(on: bool) -> tempfile::TempDir {
    home_with(&format!("one_to_one_predict: {on}\n"))
}

fn home_with(extra: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    let settings = format!("timezone: Etc/UTC\nrun_pages: false\n{extra}");
    put(temp.path(), "settings.yaml", &settings);
    temp
}

/// The owner lets an agent read business text.
fn grant(home: &Path) {
    let plugin = home.join("plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\n\
         policy:\n  agent_may_read_business: true\n",
    )
    .unwrap();
    let (code, said) = run(home, &["plugin", "add", plugin.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{said}");
}

fn save(home: &Path, text: &str) -> (Option<i32>, String) {
    let file = home.join("one-to-one.json");
    std::fs::write(&file, text).unwrap();
    run(
        home,
        &["work", "proofs", "save", "--file", file.to_str().unwrap()],
    )
}

fn list(home: &Path) -> (Option<i32>, String) {
    run(home, &["work", "proofs", "list", "--one-to-one"])
}

#[test]
fn piped_json_contains_only_counts() {
    let home = home(true);
    let check = |predictions: u64| {
        let result = output(
            home.path(),
            &["work", "proofs", "list", "--one-to-one", "--json"],
        );
        assert!(result.status.success(), "{result:?}");
        let value: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"misses":0, "predictions": predictions})
        );
    };
    check(0);
    ok(save(home.path(), &prediction("2026-11-23", "")));
    check(1);
}

fn prediction(meeting: &str, extra: &str) -> String {
    let points: Vec<String> = (1..=3)
        .map(|n| {
            format!(
                r#"{{"point":"synthetic point {n}","proof":"https://example.com/pull/{n}","action":"synthetic action {n}"}}"#
            )
        })
        .collect();
    format!(
        r#"{{"prediction":{{"meeting":"{meeting}","rating":"meets","confidence":60,{extra}"points":[{}]}}}}"#,
        points.join(",")
    )
}

const OUTCOME: &str = r#"{"outcome":{"meeting":"2026-11-23","rating":"below",
 "rating_reason":"synthetic scope reason",
 "feedback":[{"point":"synthetic point 2","predicted":2},
             {"point":"synthetic surprise","reason":"synthetic cause"}]}}"#;

fn ok(said: (Option<i32>, String)) -> String {
    assert_eq!(said.0, Some(0), "{}", said.1);
    said.1
}

fn refused(said: (Option<i32>, String), why: &str) {
    assert_eq!(said.0, Some(2), "{}", said.1);
    assert!(said.1.contains(why), "{}", said.1);
}

#[test]
fn the_step_is_off_by_default() {
    let home = home_with("");
    refused(
        save(home.path(), &prediction("2026-11-23", "")),
        "config set one_to_one_predict true",
    );
    refused(list(home.path()), "config set one_to_one_predict true");
    assert!(!home.path().join("data/work/one-to-one").exists());
}

#[test]
fn a_miss_is_kept_with_its_reason_and_read_by_the_next_prediction() {
    let home = home(true);
    let said = ok(save(home.path(), &prediction("2026-11-23", "")));
    assert!(
        said.contains("2026-11-23 saved in your private data"),
        "{said}"
    );
    let said = ok(save(home.path(), OUTCOME));
    assert!(said.contains("1 of 3 predicted points raised"), "{said}");
    assert!(said.contains("misses kept: 2"), "{said}");

    // A pipe sees counts only.
    let said = ok(list(home.path()));
    assert!(said.contains("misses: 2, predictions: 1"), "{said}");
    assert!(!said.contains("synthetic"), "{said}");

    // The next prediction must say it read the misses.
    let next = prediction("2026-12-07", "");
    refused(save(home.path(), &next), "misses_read: 2");
    ok(save(
        home.path(),
        &prediction("2026-12-07", r#""misses_read":2,"#),
    ));

    grant(home.path());
    let said = ok(list(home.path()));
    assert!(said.starts_with("Misses, newest first:\n"), "{said}");
    let miss = said
        .find("synthetic surprise. Why: synthetic cause")
        .unwrap();
    assert!(miss < said.find("Meetings:").unwrap(), "{said}");
    assert!(
        said.contains("rating below, predicted meets. Why: synthetic scope reason"),
        "{said}"
    );
    assert!(
        said.contains("2026-11-23: predicted meets (60%), real below"),
        "{said}"
    );
    assert!(
        said.contains("2026-12-07: predicted meets (60%), no outcome yet"),
        "{said}"
    );

    // Nothing reaches the rating record or the day folder.
    assert!(!home.path().join("data/work/rating.json").exists());
    assert!(!home.path().join("data/day").exists());
}

#[test]
fn an_incomplete_or_late_record_is_refused() {
    let home = home(true);
    refused(save(home.path(), OUTCOME), "no prediction is saved");
    refused(
        save(
            home.path(),
            r#"{"prediction":{"meeting":"2026-11-23","rating":"meets","confidence":60,"points":[]}}"#,
        ),
        "three points",
    );
    ok(save(home.path(), &prediction("2026-11-23", "")));
    refused(
        save(
            home.path(),
            r#"{"outcome":{"meeting":"2026-11-23","rating":"below","feedback":[]}}"#,
        ),
        "rating_reason",
    );
    refused(
        save(
            home.path(),
            r#"{"outcome":{"meeting":"2026-11-23","feedback":[{"point":"synthetic surprise"}]}}"#,
        ),
        "add its reason",
    );
    ok(save(home.path(), OUTCOME));
    refused(
        save(
            home.path(),
            &prediction("2026-11-23", r#""misses_read":2,"#),
        ),
        "already has an outcome",
    );
}

/// `record`, a one-key mapping, with a proof list beside it.
fn beside_proofs(record: &str) -> String {
    format!(
        r#"{{"proofs":[{{"claim":"synthetic importer","date":"2026-11-10","status":"shipped",
 "role":"led","co_owners":["Sam Example"],"url":"https://example.com/pull/1",
 "fetched_at":"2026-11-10","snapshot":"synthetic","verdict":"pass"}}],{}"#,
        &record[1..]
    )
}

#[test]
fn a_proof_list_beside_a_record_is_saved_with_the_step_on_or_off() {
    for on in [false, true] {
        let home = if on { home(true) } else { home_with("") };
        let file = beside_proofs(&prediction("2026-11-23", ""));
        let said = ok(save(home.path(), &file));
        assert!(said.contains("proofs saved: 1 added"), "{said}");
        let log = home.path().join("data/work/one-to-one/log.jsonl");
        assert_eq!(log.exists(), on, "{said}");
    }
}

#[test]
fn a_refused_record_beside_a_proof_list_keeps_the_list() {
    let home = home(true);
    let (code, said) = save(home.path(), &beside_proofs(OUTCOME));
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("proofs saved: 1 added"), "{said}");
    assert!(said.contains("no prediction is saved"), "{said}");
}

#[test]
fn a_refused_record_leaves_the_json_answer_whole() {
    let home = home(true);
    let file = home.path().join("one-to-one.json");
    std::fs::write(&file, beside_proofs(OUTCOME)).unwrap();
    let file = file.to_str().unwrap();
    let out = output(
        home.path(),
        &["work", "proofs", "save", "--file", file, "--json"],
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let answer: serde_json::Value = serde_json::from_str(&stdout).expect(&stdout);
    assert!(answer.is_object(), "{stdout}");
    assert!(stderr.contains("no prediction is saved"), "{stderr}");
    assert_eq!(out.status.code(), Some(2), "{stdout}{stderr}");
}

#[test]
fn the_examples_in_the_docs_run() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/proofs.md");
    let docs = std::fs::read_to_string(docs).unwrap();
    let home = home(true);
    for kind in ["prediction", "outcome"] {
        let example = docs
            .split("```yaml\n")
            .skip(1)
            .filter_map(|rest| rest.split("```").next())
            .find(|block| block.starts_with(&format!("{kind}:")))
            .unwrap();
        ok(save(home.path(), example));
    }
}
