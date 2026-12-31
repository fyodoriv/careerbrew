//! The sandboxed child lifecycle of one exercise run, the tests-then-scaling
//! run, and reference validation.
//!
//! Each run starts the language runner in a fresh empty temporary folder
//! (`cb-run-*`) with a cleared environment (`PATH` and `PYTHONHASHSEED=0`
//! only), CPU and address-space limits set in the child before `exec`, and a
//! wall-clock deadline after which the child is killed and reaped. The
//! payload goes on stdin; the last stdout line is the JSON result. Only the
//! last stderr line of a failed run is kept, so earlier stderr never leaves.

use crate::{decide, py};
use careerbrew_vault::capture::Capped;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How to start one language's runner. The program reads the payload JSON on
/// stdin and prints one JSON result line (`results`, `scale`, or `error`).
#[derive(Clone, Debug)]
pub struct Language {
    pub program: PathBuf,
    pub args: Vec<String>,
}

fn set_limits(cpu: u64) -> std::io::Result<()> {
    let cpu_limit = libc::rlimit {
        rlim_cur: cpu as libc::rlim_t,
        rlim_max: cpu as libc::rlim_t,
    };
    // SAFETY: setrlimit is async-signal-safe and only reads the struct.
    if unsafe { libc::setrlimit(libc::RLIMIT_CPU, &cpu_limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let memory = libc::rlimit {
        rlim_cur: decide::MEMORY_BYTES as libc::rlim_t,
        rlim_max: decide::MEMORY_BYTES as libc::rlim_t,
    };
    // SAFETY: as above; a refusal (macOS) is ignored like the Python runner does.
    unsafe {
        libc::setrlimit(libc::RLIMIT_AS, &memory);
    }
    Ok(())
}

fn annotate(
    mut result: Map<String, Value>,
    payload: &Value,
    category: Option<&str>,
    returncode: Option<i32>,
    wall: u64,
    cpu: u64,
) -> Value {
    result.remove("diagnostic");
    if let Some(category) = category {
        let stage = if py::truthy(payload.get("scale")) {
            "scale"
        } else {
            "tests"
        };
        result.insert(
            "diagnostic".into(),
            json!({
                "category": category,
                "stage": stage,
                "exit_code": returncode.filter(|code| *code >= 0),
                "signal": returncode.filter(|code| *code < 0).map(|code| -code),
                "wall_seconds": wall,
                "cpu_seconds": cpu,
                "memory_bytes": decide::MEMORY_BYTES,
            }),
        );
    }
    Value::Object(result)
}

fn failure(error: String, timeout: Option<bool>) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("error".into(), Value::String(error));
    out.insert("results".into(), json!([]));
    out.insert("scale".into(), json!([]));
    if let Some(timeout) = timeout {
        out.insert("timeout".into(), Value::Bool(timeout));
    }
    out
}

fn truncate(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// The most one run may print, both streams together.
const OUTPUT_BYTES: usize = 4 * 1024 * 1024;

enum Ran {
    Done(Finished),
    Late,
    TooMuch,
}

struct Finished {
    returncode: i32,
    stdout: String,
    stderr: String,
}

fn spawn_and_wait(language: &Language, input: Vec<u8>, wall: u64, cpu: u64) -> Result<Ran, String> {
    let folder = tempfile::Builder::new()
        .prefix("cb-run-")
        .tempdir()
        .map_err(|_| "cannot create the run folder")?;
    let mut command = Command::new(&language.program);
    command
        .args(&language.args)
        .current_dir(folder.path())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("PYTHONHASHSEED", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: the closure only calls setrlimit between fork and exec.
    unsafe {
        command.pre_exec(move || set_limits(cpu));
    }
    let mut child = command.spawn().map_err(|_| "cannot start the runner")?;
    let mut stdin = child.stdin.take().ok_or("the runner has no stdin")?;
    // Never joined: something the runner started can hold stdin open unread.
    std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let deadline = Instant::now() + Duration::from_secs(wall);
    let done = careerbrew_vault::capture::read_capped(&mut child, deadline, OUTPUT_BYTES)
        .map_err(|_| "cannot wait for the runner")?;
    drop(folder);
    let done = match done {
        Capped::Ended(done) => done,
        Capped::Late => return Ok(Ran::Late),
        Capped::TooMuch => return Ok(Ran::TooMuch),
    };
    let (status, stdout, stderr) = (done.status, done.stdout, done.stderr);
    let returncode = status
        .signal()
        .map(|signal| -signal)
        .or_else(|| status.code())
        .unwrap_or(-1);
    Ok(Ran::Done(Finished {
        returncode,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }))
}

fn cpu_killed(returncode: i32) -> bool {
    matches!(returncode, -9 | -24 | 152)
}

/// One child run with its limits. `wall` and `cpu` default to the test
/// limits. The result is the runner's JSON object plus a `diagnostic` when
/// the run failed or the scaling decision rejected it.
pub fn child(
    language: &Language,
    payload: &Value,
    wall: Option<u64>,
    cpu: Option<u64>,
) -> Result<Value, String> {
    let wall = wall.unwrap_or(decide::WALL_SECONDS);
    let cpu = cpu.unwrap_or(decide::CPU_SECONDS);
    let input = serde_json::to_vec(payload).map_err(|_| "cannot encode the payload")?;
    let done = match spawn_and_wait(language, input, wall, cpu)? {
        Ran::Done(done) => done,
        Ran::Late => {
            let error = format!(
                "time limit: the code ran longer than {wall} s (an infinite loop, or too slow)"
            );
            return Ok(annotate(
                failure(error, Some(true)),
                payload,
                Some("wall_timeout"),
                None,
                wall,
                cpu,
            ));
        }
        Ran::TooMuch => {
            let error = format!(
                "too much output: the run printed more than {} MB; remove print statements and try again",
                OUTPUT_BYTES / (1024 * 1024)
            );
            return Ok(annotate(
                failure(error, None),
                payload,
                Some("output_limit"),
                None,
                wall,
                cpu,
            ));
        }
    };
    let code = done.returncode;
    let status_category = if code < 0 {
        Some("signal_exit")
    } else if code != 0 {
        Some("nonzero_exit")
    } else {
        None
    };
    if code != 0 && done.stdout.trim().is_empty() {
        let reason = if cpu_killed(code) {
            "CPU time limit (too slow, or an infinite loop)".to_owned()
        } else {
            done.stderr
                .trim()
                .lines()
                .last()
                .unwrap_or("the run crashed")
                .to_owned()
        };
        return Ok(annotate(
            failure(truncate(&reason, 300), Some(cpu_killed(code))),
            payload,
            status_category,
            Some(code),
            wall,
            cpu,
        ));
    }
    let parsed = done
        .stdout
        .trim()
        .lines()
        .last()
        .and_then(|line| serde_json::from_str::<Value>(line).ok());
    let Some(Value::Object(result)) = parsed else {
        return Ok(annotate(
            failure(
                "the run printed something unexpected; remove print statements and try again"
                    .into(),
                None,
            ),
            payload,
            Some("malformed_result"),
            Some(code),
            wall,
            cpu,
        ));
    };
    let mut category = status_category;
    if category.is_none() && py::truthy(payload.get("scale")) {
        let scale = result
            .get("scale")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let decision = crate::plant::complexity(payload.get("scale"), &scale);
        if decision
            .as_ref()
            .is_some_and(|cx| cx.get("ok") != Some(&Value::Bool(true)))
        {
            category = Some(if scale.iter().any(|row| row.get("error").is_some()) {
                "scale_error"
            } else {
                "complexity_rejected"
            });
        }
    }
    Ok(annotate(result, payload, category, Some(code), wall, cpu))
}

fn tests_payload(ex: &Value, code: &str) -> Value {
    json!({
        "code": code,
        "function": ex["function"],
        "rotate_in_place": ex["id"] == "rotate-image",
        "tests": ex["tests"],
        "compare": ex.get("compare").cloned().unwrap_or_else(|| json!("exact")),
        "scale": null,
    })
}

fn sizes(spec: &Value) -> Vec<i64> {
    spec.get("sizes")
        .and_then(Value::as_array)
        .map(|sizes| sizes.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

/// Run code against every test, then (in a separate process, so a slow
/// solution keeps its test results) the scaling check.
pub fn run(language: &Language, ex: &Value, code: &str, with_scale: bool) -> Result<Value, String> {
    let wall = decide::SCALE_WALL_SECONDS;
    run_within(language, ex, code, with_scale, wall)
}

/// `run` with the wall limit of the scaling run, so a test can reach it.
pub fn run_within(
    language: &Language,
    ex: &Value,
    code: &str,
    with_scale: bool,
    scale_wall: u64,
) -> Result<Value, String> {
    let mut out = child(language, &tests_payload(ex, code), None, None)?;
    let passed = !py::truthy(out.get("error"))
        && out
            .get("results")
            .and_then(Value::as_array)
            .is_none_or(|rows| rows.iter().all(|row| py::truthy(row.get("ok"))));
    let spec = ex.get("scale").filter(|spec| py::truthy(Some(spec)));
    if let (true, Some(spec), true) = (with_scale, spec, passed) {
        let mut scale = spec.as_object().cloned().unwrap_or_default();
        scale.insert("sizes".into(), json!(decide::scale_sizes(&sizes(spec))));
        scale.insert("repeats".into(), json!(decide::SCALE_REPEATS));
        let payload =
            json!({"code": code, "function": ex["function"], "tests": [], "scale": scale});
        let sc = child(
            language,
            &payload,
            Some(scale_wall),
            Some(decide::SCALE_CPU_SECONDS),
        )?;
        let rows = sc
            .get("scale")
            .filter(|rows| py::truthy(Some(rows)))
            .cloned();
        let rows = rows.unwrap_or_else(|| {
            let row = json!({
                "n": sizes(spec).last().copied(),
                "error": "too slow",
                "reason": sc.get("error").cloned().unwrap_or_else(|| json!("")),
            });
            json!([row.clone(), row])
        });
        let object = out
            .as_object_mut()
            .ok_or("the run result is not an object")?;
        object.insert("scale".into(), rows);
        if let Some(diagnostic) = sc.get("diagnostic") {
            object.insert("diagnostic".into(), diagnostic.clone());
        }
    }
    Ok(out)
}

/// The content check for the gate: fields, then the reference solution
/// passes every test and its own complexity class.
pub fn validate(language: &Language, ex: &Value) -> Result<Vec<String>, String> {
    validate_with_scale_wall(language, ex, decide::SCALE_WALL_SECONDS)
}

fn validate_with_scale_wall(
    language: &Language,
    ex: &Value,
    scale_wall: u64,
) -> Result<Vec<String>, String> {
    let mut problems = match decide::structure(ex) {
        Ok(problems) => problems,
        Err(missing) => return Ok(missing),
    };
    let solution = ex["solution"].as_str().unwrap_or_default();
    let outcome = run_within(language, ex, solution, true, scale_wall)?;
    if py::truthy(outcome.get("error")) {
        let detail = match outcome.get("diagnostic") {
            Some(diagnostic) => py::dumps_sorted(diagnostic),
            None => outcome["error"].as_str().unwrap_or_default().to_owned(),
        };
        problems.push(format!("reference solution fails to run: {detail}"));
        return Ok(problems);
    }
    let bad: Vec<i64> = outcome
        .get("results")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| !py::truthy(row.get("ok")))
                .filter_map(|row| row.get("i").and_then(Value::as_i64))
                .collect()
        })
        .unwrap_or_default();
    if !bad.is_empty() {
        problems.push(format!(
            "reference solution fails tests {}",
            py::repr_ints(&bad)
        ));
    }
    let scale = outcome
        .get("scale")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(cx) = crate::plant::complexity(ex.get("scale"), &scale) {
        if cx.get("ok") != Some(&Value::Bool(true)) {
            let diagnostic = outcome.get("diagnostic");
            match diagnostic {
                Some(diagnostic) if diagnostic["category"] != "complexity_rejected" => {
                    problems.push(format!(
                        "reference solution scaling failed: {}",
                        py::dumps_sorted(diagnostic)
                    ));
                }
                _ => {
                    let suffix = if diagnostic.is_some() {
                        " [complexity_rejected]"
                    } else {
                        ""
                    };
                    let slope = match cx.get("slope") {
                        Some(Value::Number(number)) => py::float_repr(py::number_f64(number)),
                        _ => "None".to_owned(),
                    };
                    let expected = cx["expected"].as_str().unwrap_or_default();
                    problems.push(format!(
                        "reference solution misses its own complexity ({expected}, growth n^{slope}){suffix}"
                    ));
                }
            }
        }
    }
    Ok(problems)
}

/// Only explicit Python practice selects this adapter. The normal curriculum
/// gate has no interpreter dependency. The learner chooses an interpreter on PATH.
pub struct PythonPractice {
    pub interpreter: PathBuf,
}

/// What a person without Python 3 reads instead of a practice run.
pub const NO_PRACTICE_PYTHON: &str =
    "practice exercises need Python 3 on PATH, so install it (on macOS, run brew install python) and try again.";

const READABILITY_SKIPPED: &str = "Readability check skipped because Ruff could not run. Install Ruff in the practice environment with python3 -m pip install ruff.";

impl PythonPractice {
    /// Use the learner's `python3` from `PATH`, independent of the checkout.
    /// The runner starts from an empty folder, so the path is absolute.
    pub fn find(_repo: &Path) -> Option<Self> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .map(|folder| folder.join("python3"))
            .filter(|file| {
                file.metadata()
                    .is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0)
            })
            .find_map(|file| std::path::absolute(file).ok())
            .map(|interpreter| Self { interpreter })
    }

    /// The isolated interpreter program that runs one solution.
    pub fn language(&self) -> Result<Language, String> {
        let harness = include_str!("harness.txt");
        Ok(Language {
            program: self.interpreter.clone(),
            args: vec!["-I".into(), "-c".into(), harness.into()],
        })
    }

    pub fn run(&self, exercise: &Value, code: &str) -> Result<Value, String> {
        run(&self.language()?, exercise, code, true)
    }

    fn readability(&self, code: &str) -> Option<Vec<String>> {
        let language = Language {
            program: self.interpreter.clone(),
            args: [
                "-I",
                "-m",
                "ruff",
                "check",
                "--no-cache",
                "--select",
                "E,F,B,SIM,C4",
                "--ignore",
                "E501",
                "--output-format",
                "json",
                "-",
            ]
            .map(String::from)
            .into(),
        };
        let Ok(Ran::Done(done)) =
            spawn_and_wait(&language, code.as_bytes().to_vec(), 20, decide::CPU_SECONDS)
        else {
            return None;
        };
        if !matches!(done.returncode, 0 | 1) {
            return None;
        }
        let rows: Vec<Value> = serde_json::from_str(&done.stdout).ok()?;
        let mut codes: Vec<_> = rows
            .iter()
            .map(|r| {
                r["code"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(String::from)
            })
            .collect::<Option<_>>()?;
        if done.returncode != i32::from(!codes.is_empty()) {
            return None;
        }
        codes.sort();
        codes.dedup();
        Some(codes)
    }

    pub fn grade(&self, exercise: &Value, code: &str, outcome: &Value) -> Value {
        let mut grade = decide::grade(exercise, outcome, &[]);
        if grade["correct"] == true {
            let style = self.readability(code);
            grade = decide::grade_with_style(exercise, outcome, style.as_deref());
            if style.is_none() {
                grade["readability_warning"] = Value::from(READABILITY_SKIPPED);
            }
        }
        grade
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_checker_cannot_claim_clean_code() {
        let practice = PythonPractice {
            interpreter: "/nonexistent/practice-python".into(),
        };
        let grade = practice.grade(
            &serde_json::json!({"tests":[{}]}),
            "",
            &serde_json::json!({"results":[{"ok":true}]}),
        );
        assert_eq!(grade["readability_warning"], READABILITY_SKIPPED);
    }

    #[test]
    fn a_scaling_timeout_keeps_the_diagnostic_and_fails_validation_once() {
        let language = Language {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                concat!(
                    "case \"$(cat)\" in *'\"scale\":null'*) ",
                    "echo '{\"results\":[{\"i\":0,\"ok\":true},{\"i\":1,\"ok\":true},",
                    "{\"i\":2,\"ok\":true},{\"i\":3,\"ok\":true}],\"scale\":[]}';; ",
                    "*) echo synthetic-child-output >&2; exec sleep 30;; esac",
                )
                .into(),
            ],
        };
        let ex = json!({
            "id": "timeout-fixture", "order": 1, "pattern": "arrays and hashing",
            "difficulty": "easy", "title": "Synthetic", "statement": "Synthetic",
            "function": "solve", "signature": "solve(n)",
            "tests": vec![json!({"args": [1], "expected": 1}); 4],
            "solution": "def solve(n):\n    return n\n",
            "hints": ["one", "two"], "lesson": "Synthetic",
            "scale": {"generator": "def make(n):\n    return [n]\n", "sizes": [2, 4], "expected": "O(n)"},
        });
        let out = run_within(&language, &ex, "synthetic", true, 1).unwrap();
        assert_eq!(
            out["diagnostic"],
            json!({
                "category": "wall_timeout", "stage": "scale",
                "exit_code": null, "signal": null, "wall_seconds": 1,
                "cpu_seconds": decide::SCALE_CPU_SECONDS,
                "memory_bytes": decide::MEMORY_BYTES,
            })
        );
        assert_eq!(out["scale"][0]["error"], "too slow");
        let problems = validate_with_scale_wall(&language, &ex, 1).unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("wall_timeout"), "{problems:?}");
        assert!(!problems[0].contains("synthetic-child-output"));
    }
}
