//! A voice proposal saves no attempt until the person confirms a grade.
use careerbrew_tutor::engine;
use careerbrew_vault::transfer::Context;
use careerbrew_voice::voice::{self, TutorPractice};
use careerbrew_web::{
    http::Request,
    server::{Outcome, State},
};
use serde_json::{json, Value};
use std::{env, fs, path::Path, process::Command};

const ITEM: &str = "arrays-two-pointers-1";
const NON_ANSWER: &str = "I don't know. No clarify, no edge case, no brute force, I can't say if it returns anything, no idea of the time complexity, and no example.";
const TOKEN: &str = "synthetic-token";
const PORT: u16 = 4173;

fn cues(practice: &TutorPractice) {
    let grade = |id, text| voice::grade(practice, id, text).unwrap();
    assert!(grade(ITEM, NON_ANSWER).is_empty());
    assert!(grade(
        "beh-conflict-1",
        "I do not remember the situation, there was no result and I learned nothing."
    )
    .is_empty());
    assert!(grade(ITEM, "I don’t know the time complexity").is_empty());
    for text in [
        "A brute-force double loop is quadratic; the optimal approach uses two indices from both ends.",
        "Start with brute force, then two-pointers.",
    ] {
        assert!(grade(ITEM, text).iter().any(|id| id == "approach"));
    }
    assert_eq!(
        grade(
            ITEM,
            "Not O(n^2) but O(n) time. There are no duplicates, so I clarify the input first."
        ),
        ["clarify", "complexity"]
    );
    assert_eq!(
        grade("beh-impact-1", "We cut latency by 40.5%, no regressions."),
        ["result"]
    );
    // A cue with a symbol matches right after a number.
    assert_eq!(
        grade("beh-impact-1", "we saved 40% of the time"),
        ["result"]
    );
    assert_eq!(
        grade(
            ITEM,
            "Clarify edge cases first. Brute force is O(n^2), two pointers is O(n)."
        ),
        ["clarify", "approach", "complexity"]
    );
    assert_eq!(
        grade("beh-impact-1", "I decided and we cut cost by 30%"),
        ["ownership", "result"]
    );
}

fn post(state: &State, body: Value, expected: u16) -> Value {
    let body = body.to_string();
    let req = Request {
        method: "POST".into(),
        target: "/api/drill/voice".into(),
        headers: vec![
            ("Host".into(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".into(), TOKEN.into()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    let Outcome::Answer(reply) = state.handle(&req, body.as_bytes()) else {
        panic!("voice request forwarded");
    };
    assert_eq!(
        reply.status,
        expected,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    serde_json::from_slice(&reply.body).unwrap()
}

fn web_confirmation(root: &Path) {
    let state = State::new(
        Context::from_env().unwrap(),
        PORT,
        Some(TOKEN.into()),
        root.join("dist"),
    );
    let proposal = post(&state, json!({"item":ITEM,"text":NON_ANSWER}), 200);
    assert_eq!(proposal["met"], json!([]));
    assert!(engine::attempts(root).unwrap().is_empty());
    for bad in [
        json!({"met":"approach"}),
        json!({"met":["nope"]}),
        json!({"met":[],"source":"llm"}),
        json!({"met":[],"seconds":-1}),
    ] {
        let mut body = json!({"item":ITEM,"confirm":true,"source":"typed"});
        body.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        post(&state, body, 400);
        assert!(engine::attempts(root).unwrap().is_empty());
    }
    let done = post(
        &state,
        json!({"item":ITEM,"confirm":true,"source":proposal["source"],"met":["approach"]}),
        200,
    );
    assert_eq!(done["row"]["met"], json!(["approach"]));
    let attempts = engine::attempts(root).unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0]["met"], json!(["approach"]));
    assert_eq!(attempts[0]["graded_by"], "voice-typed");
}

fn cli_proposal(root: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["drill", "speak", ITEM, "--text", NON_ANSWER])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Proposed: none") && text.contains("Not recorded"));
    assert!(text.contains(r#"careerbrew drill answer arrays-two-pointers-1 --met """#));
    assert!(engine::attempts(root).unwrap().is_empty());
}

// One test owns this binary's environment. Give the web handler and the
// library separate homes so each must produce exactly one attempt.
#[test]
fn only_confirmed_grades_reach_the_attempt_log() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().canonicalize().unwrap();
    env::set_var("HOME", &folder);
    env::set_var("CAREERBREW_KEY_FILE", folder.join("synthetic.key"));
    env::set_var("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("DO_NOT_TRACK", "1");
    env::set_var("TZ", "UTC");
    env::remove_var("CAREERBREW_NATIVE_REPO");
    env::remove_var("CAREERBREW_RUST23_REPO");
    env::remove_var("CAREERBREW_ENCRYPT");
    let fresh = |name: &str| {
        let root = folder.join(name);
        fs::create_dir(&root).unwrap();
        fs::write(root.join(".plaintext"), "").unwrap();
        env::set_var(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&root),
        );
        root
    };
    let root = fresh("practice");
    let practice = TutorPractice::open().unwrap();
    cues(&practice);
    cli_proposal(&root);
    let out = voice::answer(&practice, ITEM, Some(NON_ANSWER), None, Some(30)).unwrap();
    assert_eq!(out["met"], json!([]));
    assert_eq!(out["recorded"], false);
    assert!(engine::attempts(&root).unwrap().is_empty());
    assert!(engine::cards(&root).unwrap().is_empty());
    assert_eq!(
        voice::record_command(ITEM, &[], Some(30)),
        r#"careerbrew drill answer arrays-two-pointers-1 --met "" --seconds 30"#
    );
    let met = ["clarify".to_owned()];
    let done = voice::confirm(&practice, ITEM, &met, "typed", Some(30)).unwrap();
    assert_eq!(done["row"]["met"], json!(met));
    assert_eq!(done["row"]["score"], 0.2);
    assert_eq!(done["row"]["graded_by"], "voice-typed");
    let err = voice::confirm(&practice, ITEM, &met, "llm", None).unwrap_err();
    assert!(err.message.contains("source"));
    let attempts = engine::attempts(&root).unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0]["item"], ITEM);
    // Only the confirmed grade scheduled a review and a readiness row.
    assert_eq!(engine::cards(&root).unwrap().len(), 1);
    let readiness = fs::read_to_string(root.join("tutor/readiness.jsonl")).unwrap();
    assert_eq!(readiness.lines().count(), 1);
    web_confirmation(&fresh("web"));
}
