//! `tests/unit/test_exercise_diagnostics.py`: a scaling run that fails in the
//! real child, a status beside a good result, and a silent exit's reason.
//! All learner code and output here is synthetic.

use careerbrew_exercises::{decide, plant, runner};
use serde_json::{json, Value};

const CANARY: &str = "CANARY-PERSON-7Q";
const LINEAR: &str = r#"[{"n":20000,"ms":14.6},{"n":63246,"ms":60.0},{"n":200000,"ms":380.0}]"#;
const SOLUTION: &str = "def solve(n):\n    return n\n";

fn exercise() -> Value {
    json!({
        "id": "diagnostic-fixture", "order": 1, "pattern": "arrays and hashing",
        "difficulty": "easy", "title": "Synthetic", "statement": "Synthetic",
        "function": "solve", "signature": "solve(n)",
        "tests": vec![json!({"args": [1], "expected": 1}); 4],
        "solution": SOLUTION, "hints": ["one", "two"], "lesson": "Synthetic",
        "scale": {"generator": "def make(n):\n    return [n]\n", "sizes": [2, 4], "expected": "O(n)"},
    })
}

fn diagnostic(category: &str, exit_code: Option<i32>, signal: Option<i32>) -> Value {
    json!({
        "category": category, "stage": "scale",
        "exit_code": exit_code, "signal": signal,
        "wall_seconds": decide::SCALE_WALL_SECONDS,
        "cpu_seconds": decide::SCALE_CPU_SECONDS,
        "memory_bytes": decide::MEMORY_BYTES,
    })
}

/// A shell child: it passes the four tests, then does `scale`.
fn stand_in(scale: &str) -> runner::Language {
    let ok = r#"{"results":[{"i":0,"ok":true},{"i":1,"ok":true},{"i":2,"ok":true},{"i":3,"ok":true}],"scale":[]}"#;
    let script = format!(
        "case \"$(cat)\" in *'\"scale\":null'*) echo '{ok}';; *) echo {CANARY} >&2; {scale};; esac"
    );
    runner::Language {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script],
    }
}

/// The run fails its scaling with this diagnostic, and validation names the
/// category without any of the child's text.
fn assert_failure(language: &runner::Language, ex: &Value, want: &Value) -> (Value, Vec<String>) {
    let code = ex["solution"].as_str().unwrap();
    let out = runner::run(language, ex, code, true).unwrap();
    assert_eq!(&out["diagnostic"], want, "{out}");
    let scale = out["scale"].as_array().unwrap();
    let decision = plant::complexity(ex.get("scale"), scale).unwrap();
    assert_eq!(decision["ok"], false, "{decision}");
    let problems = runner::validate(language, ex).unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains(want["category"].as_str().unwrap()),
        "{problems:?}"
    );
    assert!(!format!("{}{problems:?}", out["diagnostic"]).contains(CANARY));
    (out, problems)
}

#[test]
fn a_raising_generator_or_target_is_a_scale_error_in_the_real_child() {
    let language = runner::PythonPractice {
        interpreter: "python3".into(),
    }
    .language()
    .unwrap();
    let want = diagnostic("scale_error", Some(0), None);

    let mut ex = exercise();
    ex["scale"]["generator"] = json!(format!("def make(n):\n    raise ValueError('{CANARY}')\n"));
    assert_failure(&language, &ex, &want);

    let mut ex = exercise();
    ex["solution"] = json!(format!(
        "def solve(n):\n    if n > 1: raise ValueError('{CANARY}')\n    return n\n"
    ));
    assert_failure(&language, &ex, &want);
}

#[test]
fn a_status_beside_a_good_result_keeps_the_verdict() {
    let ex = exercise();
    for (end, exit_code, signal) in [("kill -9 $$", None, Some(9)), ("exit 17", Some(17), None)] {
        let language = stand_in(&format!(
            r#"echo '{{"results":[],"scale":{LINEAR},"diagnostic":{{"category":"{CANARY}","exit_code":0}}}}'; {end}"#
        ));
        let out = runner::run(&language, &ex, SOLUTION, true).unwrap();
        let decision =
            plant::complexity(ex.get("scale"), out["scale"].as_array().unwrap()).unwrap();
        assert_eq!(decision["ok"], true, "{end}: {decision}");
        assert!(
            runner::validate(&language, &ex).unwrap().is_empty(),
            "{end}"
        );
        assert_eq!(out["diagnostic"]["exit_code"], json!(exit_code), "{end}");
        assert_eq!(out["diagnostic"]["signal"], json!(signal), "{end}");
        assert!(!out["diagnostic"].to_string().contains(CANARY));
    }
}

#[test]
fn a_silent_failure_keeps_the_learner_reason() {
    let ex = exercise();
    for signal in [9, 24] {
        let language = stand_in(&format!("kill -{signal} $$"));
        let want = diagnostic("signal_exit", None, Some(signal));
        let (_, problems) = assert_failure(&language, &ex, &want);
        assert!(!problems[0].contains("CPU time limit") && !problems[0].contains("OOM"));
    }
    for code in [17, 152] {
        let language = stand_in(&format!("exit {code}"));
        let want = diagnostic("nonzero_exit", Some(code), None);
        let (out, _) = assert_failure(&language, &ex, &want);
        let reason = out["scale"][0]["reason"].as_str().unwrap();
        assert!(!reason.is_empty(), "{out}");
        assert_eq!(out["scale"][0]["error"], "too slow");
    }
}

#[test]
fn a_null_result_is_malformed() {
    let language = stand_in("echo null");
    let want = diagnostic("malformed_result", Some(0), None);
    assert_failure(&language, &exercise(), &want);
}

/// Python 3.9 cannot evaluate `dict | None` (#3066). `1 | None` raises the
/// same `TypeError` on every version that evaluates annotations, so it shows
/// that the runner leaves them unevaluated.
#[test]
fn a_signature_that_needs_a_newer_python_still_runs() {
    let language = runner::PythonPractice {
        interpreter: "python3".into(),
    }
    .language()
    .unwrap();
    let code = "def solve(n: 1 | None) -> 1 | None:\n    return n\n";
    let out = runner::run(&language, &exercise(), code, false).unwrap();
    assert_eq!(out.get("error"), None, "{out}");
    assert_eq!(out["results"][0]["ok"], true, "{out}");
}
