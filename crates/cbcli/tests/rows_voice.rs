//! `tests/unit/test_voice.py`: local speech-to-text, rubric grading, the typed
//! fallback and the web drill route. Synthetic fixtures only.

use careerbrew_tutor::engine;
use careerbrew_vault::transfer::Context;
use careerbrew_voice::voice::{self, TutorPractice};
use careerbrew_web::{
    http::Request,
    server::{Outcome, State, JOB_PATHS},
};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard},
};

const TOKEN: &str = "synthetic-token";
const PORT: u16 = 4173;
const BEHAVIORAL: &str = "beh-impact-1";

struct World {
    dir: tempfile::TempDir,
    root: PathBuf,
    _env: MutexGuard<'static, ()>,
}

/// One synthetic data root. The lock keeps `cargo test` threads apart.
fn world() -> World {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    fs::create_dir_all(&root).unwrap();
    env::set_var("HOME", &base);
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    env::set_var("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_ENCRYPT", "off");
    env::set_var("DO_NOT_TRACK", "1");
    env::set_var("TZ", "UTC");
    env::remove_var("CAREERBREW_NATIVE_REPO");
    env::remove_var("CAREERBREW_RUST23_REPO");
    fs::write(root.join(".plaintext"), "").unwrap();
    World {
        dir,
        root,
        _env: guard,
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/voice")
        .canonicalize()
        .unwrap()
}

fn speech(w: &World, command: &str) {
    fs::write(
        w.root.join("settings.yaml"),
        format!("stt_command: {}\n", json!(command)),
    )
    .unwrap();
}

fn fake_engine(w: &World) {
    speech(
        w,
        &format!("'{}' {{audio}}", fixtures().join("fake-stt.sh").display()),
    );
}

fn met(value: &Value) -> Vec<String> {
    let mut ids: Vec<String> = serde_json::from_value(value.clone()).unwrap();
    ids.sort();
    ids
}

#[test]
fn a_spoken_answer_is_transcribed_graded_and_recorded_only_on_confirm() {
    let w = world();
    fake_engine(&w);
    let practice = TutorPractice::open().unwrap();
    let audio = fixtures().join("behavioral-answer.wav");
    let out = voice::answer(&practice, BEHAVIORAL, None, Some(&audio), None).unwrap();
    assert_eq!(out["source"], "audio");
    assert!(
        !out["transcript"].as_str().unwrap().contains("[00:"),
        "{out}"
    );
    let want = ["ownership", "result", "star"];
    assert_eq!(met(&out["met"]), want);
    assert_eq!(out["recorded"], false);
    assert!(engine::attempts(&w.root).unwrap().is_empty());

    let ids = met(&out["met"]);
    let done = voice::confirm(&practice, BEHAVIORAL, &ids, "audio", None).unwrap();
    assert_eq!(met(&done["row"]["met"]), want);
    assert_eq!(done["row"]["graded_by"], "voice-audio");
    let attempts = engine::attempts(&w.root).unwrap();
    let last = attempts.last().unwrap();
    assert_eq!(last["item"], BEHAVIORAL);
    assert_eq!(last.get("transcript"), None, "{last}");
}

#[test]
fn a_typed_answer_is_graded_the_same_way() {
    let _w = world();
    let practice = TutorPractice::open().unwrap();
    let text = "Let me clarify edge cases. Brute force is O(n^2); two pointers is O(n) time, constant space.";
    let out = voice::answer(&practice, "arrays-two-pointers-1", Some(text), None, None).unwrap();
    assert_eq!(met(&out["met"]), ["approach", "clarify", "complexity"]);
    assert_eq!(out["source"], "typed");
}

#[test]
fn a_cue_with_a_symbol_matches_after_a_number() {
    let _w = world();
    let practice = TutorPractice::open().unwrap();
    let met = voice::grade(&practice, BEHAVIORAL, "we saved 40% of the time").unwrap();
    assert!(met.iter().any(|id| id == "result"), "{met:?}");
}

#[test]
fn no_engine_and_no_answer_name_the_fix() {
    let _w = world();
    let practice = TutorPractice::open().unwrap();
    let audio = fixtures().join("behavioral-answer.wav");
    let error = voice::answer(&practice, BEHAVIORAL, None, Some(&audio), None).unwrap_err();
    assert_eq!(error.class, "VoiceError");
    assert!(error.message.contains("stt_model"), "{}", error.message);
    let error = voice::answer(&practice, BEHAVIORAL, Some("  "), None, None).unwrap_err();
    assert_eq!(error.class, "VoiceError");
    assert!(
        error.message.contains("give an answer"),
        "{}",
        error.message
    );
}

#[test]
fn a_speech_command_without_the_audio_placeholder_is_refused() {
    let w = world();
    // The owner of this temporary home, for owner-only commands.
    fs::write(w.dir.path().join(".data.careerbrew-test-owner"), "").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["config", "set", "stt_command", "whisper-cli -f"])
        .env("CAREERBREW_TEST_OWNER", "1")
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&[out.stdout.clone(), out.stderr.clone()].concat()).into_owned();
    assert!(!out.status.success(), "{out:?}");
    assert!(text.contains("placeholder"), "{text}");
    let saved = fs::read_to_string(w.root.join("settings.yaml")).unwrap_or_default();
    assert!(!saved.contains("stt_command"), "{saved}");
}

/// Standard base64 with padding, as a browser sends an upload.
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (0..3).fold(0u32, |n, i| n << 8 | u32::from(*chunk.get(i).unwrap_or(&0)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ABC[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// One request to the native web server: the status and the JSON body.
fn call(state: &State, method: &str, target: &str, body: Option<Value>) -> (u16, Value) {
    let body = body.map(|body| body.to_string()).unwrap_or_default();
    let mut headers = vec![
        ("Host".into(), format!("127.0.0.1:{PORT}")),
        ("X-Careerbrew-Token".into(), TOKEN.into()),
    ];
    if method == "POST" {
        headers.push(("Content-Length".into(), body.len().to_string()));
    }
    let req = Request {
        method: method.into(),
        target: target.into(),
        headers,
        http09: false,
    };
    let Outcome::Answer(reply) = state.handle(&req, body.as_bytes()) else {
        panic!("{method} {target} was forwarded");
    };
    (reply.status, serde_json::from_slice(&reply.body).unwrap())
}

#[test]
fn the_web_route_grades_uploaded_audio_and_typed_answers() {
    let w = world();
    fake_engine(&w);
    let state = State::new(
        Context::from_env().unwrap(),
        PORT,
        Some(TOKEN.into()),
        w.root.join("dist"),
    );
    let (status, view) = call(&state, "GET", "/api/drill", None);
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["stt"], true);
    assert!(!view["criteria"].as_array().unwrap().is_empty(), "{view}");

    let wav = fs::read(fixtures().join("behavioral-answer.wav")).unwrap();
    let raw = base64(&wav);
    let upload = json!({"item": BEHAVIORAL, "audio": raw, "mime": "audio/wav"});
    let (status, out) = call(&state, "POST", "/api/drill/voice", Some(upload.clone()));
    assert_eq!(status, 200, "{out}");
    assert_eq!(out["source"], "audio");
    assert_eq!(met(&out["met"]), ["ownership", "result", "star"]);

    let typed = json!({"item": BEHAVIORAL, "text": "I decided and we cut cost by 30%"});
    let (status, out) = call(&state, "POST", "/api/drill/voice", Some(typed));
    assert_eq!(status, 200, "{out}");
    let ids = met(&out["met"]);
    assert!(ids.iter().any(|id| id == "ownership"), "{ids:?}");
    assert!(ids.iter().any(|id| id == "result"), "{ids:?}");
    assert!(engine::attempts(&w.root).unwrap().is_empty());

    let bad = json!({"item": BEHAVIORAL, "audio": "not base64!!", "mime": "audio/wav"});
    let (status, out) = call(&state, "POST", "/api/drill/voice", Some(bad));
    assert_eq!(status, 400, "{out}");
    assert!(
        out.to_string().contains("Only base64 data is allowed"),
        "{out}"
    );

    speech(&w, "false {audio}");
    let (status, out) = call(&state, "POST", "/api/drill/voice", Some(upload));
    assert_eq!(status, 400, "{out}");
    assert!(out.to_string().contains("speech-to-text failed"), "{out}");
}

#[test]
fn the_voice_route_is_a_job_hunt_path() {
    assert!(JOB_PATHS
        .iter()
        .any(|path| "/api/drill/voice".starts_with(path)));
}
